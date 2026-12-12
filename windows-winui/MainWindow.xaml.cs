using System;
using System.Diagnostics;
using System.IO;
using System.Text.Json.Nodes;
using System.Threading.Tasks;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Documents;
using Microsoft.UI.Xaml.Media.Imaging;
using Microsoft.Web.WebView2.Core;
using Windows.Graphics;

namespace Lampa.WinUI;

/// <summary>
/// Окно Lampa: узкий заголовок и страница из папки <c>web</c> рядом с программой. Устройство
/// окна, полный экран и флаги WebView2 перенесены из Anivox.
/// </summary>
public sealed partial class MainWindow : Window
{
    /// <summary>Адрес страницы Tauri-версии: к нему привязаны настройки, история и плагины.</summary>
    private const string PageHost = "tauri.localhost";
    private const string PageOrigin = "http://" + PageHost;
    private const string IndexUrl = PageOrigin + "/index.html";

    // NVIDIA RTX VSR / TrueHDR через видеооверлеи DirectComposition и аппаратное декодирование.
    private const string BrowserArgs =
        "--use-angle=d3d11 --enable-features=NvidiaVpSuperResolution,NvidiaVpTrueHDR," +
        "DirectCompositionVideoOverlays,DirectCompositionLetterboxVideoOptimization," +
        "DirectCompositionScalableVideoProcessing,DirectCompositionUseNV12DecodeSwapChain," +
        "UseD3D11VideoProcessor,D3D11VideoDecoder,HardwareAcceleratedVideoDecode,AllowDcompOverlaysInBackbuffer " +
        "--disable-features=msEdgeVideoSuperResolution,msWebOOUI,msPdfOOUI,msSmartScreenProtection " +
        "--enable-nv12-dxgi-video --ignore-gpu-blocklist --enable-gpu-rasterization --force-high-performance-gpu " +
        "--autoplay-policy=no-user-gesture-required";

    private const string WebView2Url = "https://go.microsoft.com/fwlink/p/?LinkId=2124703";

    private readonly IntPtr _hwnd;
    private readonly LampaCore _core = new();
    private readonly JsonObject _state;
    private readonly DispatcherQueueTimer _stateTimer;
    private CoreWebView2Controller? _controller;
    private DispatcherQueueTimer? _hostFixTimer;
    private bool _fullScreen;
    /// <summary>Окно закрыто: ответы фоновых задач больше не показываются.</summary>
    private bool _closed;
    /// <summary>Размер окна до полного экрана: страница занимает его раньше, чем окно вернётся.</summary>
    private SizeInt32 _windowedClient;
    private bool _windowedMaximized;
    private AppWindowPresenter? _windowedPresenter;

    private CoreWebView2? Page => _controller?.CoreWebView2;

    public MainWindow()
    {
        InitializeComponent();
        _hwnd = WinRT.Interop.WindowNative.GetWindowHandle(this);

        ExtendsContentIntoTitleBar = true;
        SetTitleBar(TitleBar);
        AppWindow.TitleBar.PreferredHeightOption = TitleBarHeightOption.Standard;
        var iconPath = Path.Combine(AppContext.BaseDirectory, "Assets", "icon.ico");
        AppWindow.SetIcon(iconPath);
        TitleIcon.Source = new BitmapImage(new Uri(iconPath));
        if (AppWindow.Presenter is OverlappedPresenter overlapped)
        {
            overlapped.PreferredMinimumWidth = 800;
            overlapped.PreferredMinimumHeight = 500;
        }

        _state = _core.LoadWindow();
        RestoreGeometry();
        _stateTimer = DispatcherQueue.CreateTimer();
        _stateTimer.Interval = TimeSpan.FromMilliseconds(600);
        _stateTimer.IsRepeating = false;
        _stateTimer.Tick += (_, _) => FlushState();

        InitTray(iconPath);
        InitUpdates();

        _core.CoreEvent += value => DispatcherQueue.TryEnqueue(() => ForwardEvent(value));
        _core.StartTorrServer();

        ContentHost.SizeChanged += (_, _) => PlaceContent();
        ContentHost.Loaded += (_, _) => ContentHost.XamlRoot.Changed += (_, _) => PlaceContent();
        AppWindow.Changed += OnAppWindowChanged;
        Activated += (_, e) =>
        {
            if (e.WindowActivationState != WindowActivationState.Deactivated)
            {
                _controller?.MoveFocus(CoreWebView2MoveFocusReason.Programmatic);
            }
        };
        AppWindow.Closing += OnClosing;
        Closed += (_, _) => Shutdown();

        _ = StartPageAsync();
    }

    /// <summary>Короткая подпись рядом с названием (ход загрузки обновления); null убирает её.</summary>
    private void SetTitleNote(string? text)
    {
        TitleNote.Text = text ?? "";
        TitleNote.Visibility = text is null ? Visibility.Collapsed : Visibility.Visible;
    }

    // ---- WebView2 ----------------------------------------------------------------------------

    /// <summary>На Windows 10 без обновлений или в урезанной сборке WebView2 может не быть.</summary>
    private static bool IsWebView2Installed()
    {
        try
        {
            return !string.IsNullOrEmpty(CoreWebView2Environment.GetAvailableBrowserVersionString());
        }
        catch (Exception)
        {
            return false;
        }
    }

    private void ShowWebView2Missing()
    {
        ErrorText.Text = "";
        ErrorText.Inlines.Add(new Run
        {
            Text = "Для Lampa нужен Microsoft Edge WebView2 Runtime, а на этом компьютере его нет.\n\n",
        });
        var link = new Hyperlink { NavigateUri = new Uri(WebView2Url) };
        link.Inlines.Add(new Run { Text = "Скачать с сайта Microsoft" });
        ErrorText.Inlines.Add(link);
        ErrorText.Inlines.Add(new Run { Text = "\n\nУстановите его и запустите Lampa снова." });
        ErrorText.Visibility = Visibility.Visible;
    }

    private async Task StartPageAsync()
    {
        if (!IsWebView2Installed())
        {
            ShowWebView2Missing();
            return;
        }
        try
        {
            await InitWebViewAsync();
        }
        catch (Exception ex)
        {
            ErrorText.Text = "Не удалось открыть Lampa: " + ex.Message +
                "\n\nЕсли запущена прежняя версия Lampa, закройте её (значок в трее → «Выход») и запустите программу снова.";
            ErrorText.Visibility = Visibility.Visible;
        }
    }

    private async Task InitWebViewAsync()
    {
        var options = new CoreWebView2EnvironmentOptions { AdditionalBrowserArguments = BrowserArgs };
        var env = await CoreWebView2Environment.CreateWithOptionsAsync(null, LampaCore.ProfileDir, options);

        // Оконный режим: у WebView2 свой HWND и дерево DirectComposition. С XAML-элементом WebView2
        // не работает RTX VSR.
        _controller = await env.CreateCoreWebView2ControllerAsync(
            CoreWebView2ControllerWindowReference.CreateFromWindowHandle((ulong)_hwnd));
        _controller.DefaultBackgroundColor = Microsoft.UI.ColorHelper.FromArgb(255, 29, 31, 32);
        PlaceContent();

        WebViewHostFix.Apply(_hwnd);
        _hostFixTimer = DispatcherQueue.CreateTimer();
        _hostFixTimer.Interval = TimeSpan.FromSeconds(1);
        _hostFixTimer.Tick += (_, _) => WebViewHostFix.Apply(_hwnd);
        _hostFixTimer.Start();

        var page = _controller.CoreWebView2;
        page.Settings.IsStatusBarEnabled = false;
        page.Settings.IsZoomControlEnabled = false;
        page.Settings.IsPinchZoomEnabled = false;
#if !DEBUG
        page.Settings.AreDevToolsEnabled = false;
#endif
        page.SetVirtualHostNameToFolderMapping(
            PageHost, Path.Combine(AppContext.BaseDirectory, "web"), CoreWebView2HostResourceAccessKind.DenyCors);
        page.NavigationStarting += OnNavigationStarting;
        page.NavigationCompleted += (_, _) => WebViewHostFix.Apply(_hwnd);
        page.ContainsFullScreenElementChanged += (_, _) => SetFullScreen(page.ContainsFullScreenElement);
        page.NewWindowRequested += OnNewWindowRequested;
        page.WebMessageReceived += OnWebMessage;

        await page.AddScriptToExecuteOnDocumentCreatedAsync(_core.PageScript());
        page.Navigate(IndexUrl);
        _controller.MoveFocus(CoreWebView2MoveFocusReason.Programmatic);
    }

    private static bool IsAppUrl(string? url) =>
        Uri.TryCreate(url, UriKind.Absolute, out var uri) &&
        uri.GetLeftPart(UriPartial.Authority).Equals(PageOrigin, StringComparison.OrdinalIgnoreCase);

    /// <summary>В окне живёт только Lampa; ссылки на сайты открываются в браузере.</summary>
    private void OnNavigationStarting(CoreWebView2 sender, CoreWebView2NavigationStartingEventArgs e)
    {
        if (IsAppUrl(e.Uri))
        {
            // Lampa меняет адрес на «/?card=…» и может перезагрузить страницу, а сопоставленная
            // папка не отдаёт index.html для «/».
            var uri = new Uri(e.Uri);
            if (uri.AbsolutePath == "/")
            {
                e.Cancel = true;
                DispatcherQueue.TryEnqueue(() => sender.Navigate(IndexUrl + uri.Query));
            }
            return;
        }
        e.Cancel = true;
        if (e.IsUserInitiated)
        {
            OpenInBrowser(e.Uri);
        }
    }

    private void OnNewWindowRequested(CoreWebView2 sender, CoreWebView2NewWindowRequestedEventArgs e)
    {
        e.Handled = true;
        if (e.IsUserInitiated)
        {
            OpenInBrowser(e.Uri);
        }
    }

    /// <summary>Ядро пропускает только http и https.</summary>
    private void OpenInBrowser(string url)
    {
        var args = new JsonObject { ["url"] = url }.ToJsonString();
        Task.Run(() => _core.Invoke("open_url", args));
    }

    /// <summary>
    /// Вызов ядра из <c>bridge.js</c>. Команды принимаются только от страницы приложения, и
    /// ответы не уходят странице с другим адресом.
    /// </summary>
    private void OnWebMessage(CoreWebView2 sender, CoreWebView2WebMessageReceivedEventArgs e)
    {
        if (!IsAppUrl(e.Source))
        {
            return;
        }

        long id;
        string command;
        string? args;
        try
        {
            var message = JsonNode.Parse(e.WebMessageAsJson)!.AsObject();
            id = message["id"]!.GetValue<long>();
            command = message["cmd"]!.GetValue<string>();
            args = message["args"]?.ToJsonString();
        }
        catch (Exception)
        {
            return;
        }

        Task.Run(() =>
        {
            CoreResult result;
            try
            {
                result = _core.Invoke(command, args);
            }
            catch (Exception ex)
            {
                result = new CoreResult(false, ex.Message);
            }
            DispatcherQueue.TryEnqueue(() =>
            {
                var reply = new JsonObject { ["id"] = id, ["ok"] = result.Ok };
                if (result.Ok)
                {
                    reply["value"] = JsonNode.Parse(result.Text);
                }
                else
                {
                    reply["error"] = result.Text;
                }
                PostToPage(reply);
            });
        });
    }

    private void ForwardEvent(JsonObject value)
    {
        if (value["type"]?.GetValue<string>() is { } type)
        {
            value.Remove("type");
            PostToPage(new JsonObject { ["event"] = type, ["data"] = value });
        }
    }

    private void PostToPage(JsonObject message)
    {
        // Ответ ядра мог встать в очередь до закрытия окна.
        if (!_closed && Page is { } page && IsAppUrl(page.Source))
        {
            page.PostWebMessageAsJson(message.ToJsonString());
        }
    }

    // ---- Размещение и полный экран -----------------------------------------------------------

    private void SetFullScreen(bool fullScreen)
    {
        if (_fullScreen == fullScreen)
        {
            return;
        }
        _fullScreen = fullScreen;
        TitleBar.Visibility = fullScreen ? Visibility.Collapsed : Visibility.Visible;

        // Windows считает окно WinUI полноэкранным по его presenter, а не по размеру: с обычным
        // панель задач остаётся поверх видео. Переключение presenter проводит развёрнутое окно через
        // обычный размер и на миг показывает рамку, поэтому:
        // - при входе рамка не занимает места (WM_NCCALCSIZE), а обычный размер развёрнутого окна
        //   временно равен монитору; панель задач узнаёт о полном экране после переключения;
        // - стиль окна вручную не меняется: при выходе presenter возвращает рамку за один шаг;
        // - при возврате к развёрнутому окну страница получает итоговое место до переключения.
        // Анимации DWM на это время выключены. Подробности и замеры — в репозитории Anivox.
        TaskbarFullscreen.SuppressTransitions(_hwnd);
        if (fullScreen)
        {
            _windowedClient = AppWindow.ClientSize;
            _windowedPresenter = AppWindow.Presenter;
            _windowedMaximized = _windowedPresenter is OverlappedPresenter { State: OverlappedPresenterState.Maximized };
            var display = DisplayArea.GetFromWindowId(AppWindow.Id, DisplayAreaFallback.Nearest);
            TaskbarFullscreen.Enter(_hwnd, display.OuterBounds, display.WorkArea);
            AppWindow.SetPresenter(AppWindowPresenterKind.FullScreen);
            TaskbarFullscreen.Entered(_hwnd);
        }
        else
        {
            if (_windowedMaximized && _controller is not null && ContentHost.XamlRoot is not null)
            {
                var top = Math.Round(TitleBar.Height * ContentHost.XamlRoot.RasterizationScale);
                _controller.Bounds = new Windows.Foundation.Rect(
                    0, top, _windowedClient.Width, Math.Max(0, _windowedClient.Height - top));
            }
            AppWindow.SetPresenter(_windowedPresenter ?? OverlappedPresenter.Create());
            _windowedPresenter = null;
            TaskbarFullscreen.Leave(_hwnd);
        }
        PlaceContent();
    }

    /// <summary>
    /// Ставит страницу под заголовок (в полном экране — на всё окно). Считает от размера окна:
    /// XAML пересчитывает разметку на несколько кадров позже, и страница успела бы прыгнуть.
    /// </summary>
    private void PlaceContent()
    {
        if (_controller is null || ContentHost.XamlRoot is null)
        {
            return;
        }
        var client = AppWindow.ClientSize;
        var top = _fullScreen ? 0 : Math.Round(TitleBar.Height * ContentHost.XamlRoot.RasterizationScale);
        _controller.Bounds = new Windows.Foundation.Rect(0, top, client.Width, Math.Max(0, client.Height - top));
    }

    private void RestoreGeometry()
    {
        var size = new SizeInt32(_state["width"]?.GetValue<int>() ?? 1280, _state["height"]?.GetValue<int>() ?? 800);
        if (_state["x"]?.GetValue<int>() is int x && _state["y"]?.GetValue<int>() is int y &&
            new RectInt32(x, y, size.Width, size.Height) is var rect &&
            // Прежнее место годится, только пока этот монитор подключён.
            DisplayArea.GetFromRect(rect, DisplayAreaFallback.None) is not null)
        {
            AppWindow.MoveAndResize(rect);
        }
        else
        {
            var area = DisplayArea.GetFromWindowId(AppWindow.Id, DisplayAreaFallback.Primary).WorkArea;
            AppWindow.MoveAndResize(new RectInt32(
                area.X + Math.Max(0, (area.Width - size.Width) / 2),
                area.Y + Math.Max(0, (area.Height - size.Height) / 2),
                size.Width, size.Height));
        }

        if (_state["maximized"]?.GetValue<bool>() == true && AppWindow.Presenter is OverlappedPresenter presenter)
        {
            presenter.Maximize();
        }
    }

    private void RecordGeometry()
    {
        if (_fullScreen || AppWindow.Presenter is not OverlappedPresenter presenter ||
            presenter.State == OverlappedPresenterState.Minimized)
        {
            return;
        }
        _state["maximized"] = presenter.State == OverlappedPresenterState.Maximized;
        if (presenter.State == OverlappedPresenterState.Restored)
        {
            _state["x"] = AppWindow.Position.X;
            _state["y"] = AppWindow.Position.Y;
            _state["width"] = AppWindow.Size.Width;
            _state["height"] = AppWindow.Size.Height;
        }
        _stateTimer.Stop();
        _stateTimer.Start();
    }

    private void FlushState()
    {
        _stateTimer.Stop();
        var result = _core.SaveWindow(_state);
        if (!result.Ok)
        {
            Debug.WriteLine($"Не удалось сохранить размер окна: {result.Text}");
        }
    }

    private void OnAppWindowChanged(AppWindow sender, AppWindowChangedEventArgs args)
    {
        if (args.DidPositionChange || args.DidSizeChange || args.DidPresenterChange)
        {
            RecordGeometry();
        }
        if (_controller is null)
        {
            return;
        }
        if (args.DidPositionChange)
        {
            _controller.NotifyParentWindowPositionChanged();
        }
        if (args.DidPresenterChange || args.DidSizeChange || args.DidVisibilityChange)
        {
            // Свёрнутое или спрятанное в трей окно не рисуется, как фоновая вкладка.
            var minimized = AppWindow.Presenter is OverlappedPresenter { State: OverlappedPresenterState.Minimized };
            _controller.IsVisible = AppWindow.IsVisible && !minimized;
        }
    }

    // ---- Показ и выход -----------------------------------------------------------------------

    /// <summary>Показывает окно после клика в трее или повторного запуска программы.</summary>
    public void ShowFromTray()
    {
        AppWindow.Show();
        if (AppWindow.Presenter is OverlappedPresenter { State: OverlappedPresenterState.Minimized } presenter)
        {
            presenter.Restore();
        }
        Activate();
        WinActivate.BringToFront(_hwnd);
    }

    /// <summary>«Выход»: закрывает программу, даже если крестик прячет окно в трей.</summary>
    private void ExitApp()
    {
        _exiting = true;
        Close();
    }

    private void Shutdown()
    {
        _closed = true;
        FlushState();
        _tray.Dispose();
        _hostFixTimer?.Stop();
        _controller?.Close();
        _controller = null;
        _core.Shutdown();
        Application.Current.Exit();
    }
}
