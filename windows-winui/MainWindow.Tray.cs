using System.Diagnostics;
using Microsoft.UI.Windowing;

namespace Lampa.WinUI;

/// <summary>Значок в трее и поведение крестика.</summary>
public sealed partial class MainWindow
{
    private TrayIcon _tray = null!; // создаётся в конструкторе окна
    private bool _exiting;

    private void InitTray(string iconPath)
    {
        _tray = new TrayIcon(iconPath, _core.MinimizeToTray);
        _tray.Toggle += () =>
        {
            var minimized = AppWindow.Presenter is OverlappedPresenter { State: OverlappedPresenterState.Minimized };
            if (AppWindow.IsVisible && !minimized)
            {
                HideToTray();
            }
            else
            {
                ShowFromTray();
            }
        };
        _tray.Open += ShowFromTray;
        _tray.ToggleMinimize += ToggleMinimizeToTray;
        _tray.CheckUpdates += () => CheckForUpdates(manual: true);
        _tray.Quit += ExitApp;
    }

    /// <summary>Крестик прячет окно в трей, если это включено и значок действительно показан.</summary>
    private void OnClosing(AppWindow sender, AppWindowClosingEventArgs args)
    {
        if (!_exiting && _tray.IsShown && _tray.MinimizeToTray)
        {
            args.Cancel = true;
            HideToTray();
        }
    }

    private void HideToTray()
    {
        FlushState();
        if (_fullScreen)
        {
            SetFullScreen(false);
        }
        AppWindow.Hide();
    }

    private void ToggleMinimizeToTray()
    {
        var enabled = !_tray.MinimizeToTray;
        var result = _core.SaveMinimizeToTray(enabled);
        if (result.Ok)
        {
            _tray.MinimizeToTray = enabled;
        }
        else
        {
            Debug.WriteLine($"Не удалось сохранить настройку трея: {result.Text}");
        }
    }
}
