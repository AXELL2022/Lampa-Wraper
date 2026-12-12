using System;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace Lampa.WinUI;

/// <summary>
/// Обёртка над <c>lampa_ffi.dll</c> (<c>windows-winui/native</c>): внешние плееры, TorrServer,
/// настройки и обновления. Живёт до конца процесса.
/// </summary>
internal sealed class LampaCore
{
    private const string Dll = "lampa_ffi";

    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    private delegate void EventCallback(IntPtr json, IntPtr user);

    [UnmanagedFunctionPointer(CallingConvention.Cdecl)]
    private delegate void ProgressCallback(ulong received, ulong total, IntPtr user);

    [DllImport(Dll, CallingConvention = CallingConvention.Cdecl)]
    private static extern IntPtr lampa_create(
        [MarshalAs(UnmanagedType.LPUTF8Str)] string configDir,
        [MarshalAs(UnmanagedType.LPUTF8Str)] string dataDir,
        [MarshalAs(UnmanagedType.LPUTF8Str)] string webBridge,
        [MarshalAs(UnmanagedType.LPUTF8Str)] string torrServerExe,
        EventCallback callback,
        IntPtr user);

    [DllImport(Dll, CallingConvention = CallingConvention.Cdecl)]
    private static extern void lampa_free(IntPtr text);

    [DllImport(Dll, CallingConvention = CallingConvention.Cdecl)]
    private static extern void lampa_start_torrserver(IntPtr lampa);

    [DllImport(Dll, CallingConvention = CallingConvention.Cdecl)]
    private static extern void lampa_shutdown(IntPtr lampa);

    [DllImport(Dll, CallingConvention = CallingConvention.Cdecl)]
    private static extern int lampa_invoke(
        IntPtr lampa,
        [MarshalAs(UnmanagedType.LPUTF8Str)] string command,
        [MarshalAs(UnmanagedType.LPUTF8Str)] string? argsJson,
        out IntPtr result);

    [DllImport(Dll, CallingConvention = CallingConvention.Cdecl)]
    private static extern int lampa_page_script(IntPtr lampa, out IntPtr result);

    [DllImport(Dll, CallingConvention = CallingConvention.Cdecl)]
    private static extern int lampa_window_load(IntPtr lampa, out IntPtr result);

    [DllImport(Dll, CallingConvention = CallingConvention.Cdecl)]
    private static extern int lampa_window_save(
        IntPtr lampa,
        [MarshalAs(UnmanagedType.LPUTF8Str)] string stateJson,
        out IntPtr result);

    [DllImport(Dll, CallingConvention = CallingConvention.Cdecl)]
    private static extern int lampa_tray_load(IntPtr lampa);

    [DllImport(Dll, CallingConvention = CallingConvention.Cdecl)]
    private static extern int lampa_tray_save(IntPtr lampa, int enabled, out IntPtr result);

    [DllImport(Dll, CallingConvention = CallingConvention.Cdecl)]
    private static extern int lampa_update_check(IntPtr lampa, out IntPtr result);

    [DllImport(Dll, CallingConvention = CallingConvention.Cdecl)]
    private static extern int lampa_update_download(
        IntPtr lampa,
        [MarshalAs(UnmanagedType.LPUTF8Str)] string reviewedJson,
        ProgressCallback progress,
        IntPtr user,
        out IntPtr result);

    private readonly EventCallback _callback; // не даём сборщику мусора убрать делегат, пока им пользуется Rust
    private readonly IntPtr _handle;

    /// <summary>Событие ядра (JSON). Приходит из фонового потока.</summary>
    public event Action<JsonObject>? CoreEvent;

    /// <summary>
    /// Те же папки, что у Tauri-версии: настройки и профиль WebView2 со всеми данными Lampa.
    /// Переменные окружения подменяют их при разработке, чтобы не трогать настоящий профиль.
    /// </summary>
    public static string ConfigDir { get; } =
        Environment.GetEnvironmentVariable("LAMPA_CONFIG_DIR") is { Length: > 0 } dir
            ? dir
            : Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "com.lampa.desktop");

    public static string ProfileDir { get; } =
        Environment.GetEnvironmentVariable("LAMPA_PROFILE_DIR") is { Length: > 0 } dir
            ? dir
            : Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "com.lampa.desktop");

    public LampaCore()
    {
        _callback = OnEvent;
        var torrServer = Path.Combine(AppContext.BaseDirectory, "TorrServer.exe");
        _handle = lampa_create(ConfigDir, ProfileDir, ReadBridge(), torrServer, _callback, IntPtr.Zero);
        if (_handle == IntPtr.Zero)
        {
            throw new InvalidOperationException("Не удалось запустить ядро Lampa");
        }
    }

    private static string ReadBridge()
    {
        using var stream = Assembly.GetExecutingAssembly().GetManifestResourceStream("bridge.js")
            ?? throw new InvalidOperationException("В сборке нет bridge.js");
        using var reader = new StreamReader(stream);
        return reader.ReadToEnd();
    }

    private void OnEvent(IntPtr json, IntPtr user)
    {
        try
        {
            if (JsonNode.Parse(Marshal.PtrToStringUTF8(json) ?? "") is JsonObject value)
            {
                CoreEvent?.Invoke(value);
            }
        }
        catch (Exception)
        {
            // Исключение не должно уйти в Rust.
        }
    }

    private static CoreResult Take(int code, IntPtr text)
    {
        try
        {
            return new CoreResult(code == 0, Marshal.PtrToStringUTF8(text) ?? "");
        }
        finally
        {
            lampa_free(text);
        }
    }

    public void StartTorrServer() => lampa_start_torrserver(_handle);

    /// <summary>Останавливает TorrServer и загрузку обновления.</summary>
    public void Shutdown() => lampa_shutdown(_handle);

    /// <summary>Команда страницы. Блокирует: вызывать не из потока интерфейса.</summary>
    public CoreResult Invoke(string command, string? argsJson) =>
        Take(lampa_invoke(_handle, command, argsJson, out var result), result);

    public string PageScript()
    {
        var script = Take(lampa_page_script(_handle, out var result), result);
        return script.Ok ? JsonSerializer.Deserialize<string>(script.Text) ?? "" : "";
    }

    public JsonObject LoadWindow()
    {
        var state = Take(lampa_window_load(_handle, out var result), result);
        return state.Ok && JsonNode.Parse(state.Text) is JsonObject value ? value : new JsonObject();
    }

    public CoreResult SaveWindow(JsonObject state) =>
        Take(lampa_window_save(_handle, state.ToJsonString(), out var result), result);

    public bool MinimizeToTray => lampa_tray_load(_handle) != 0;

    public CoreResult SaveMinimizeToTray(bool enabled) =>
        Take(lampa_tray_save(_handle, enabled ? 1 : 0, out var result), result);

    /// <summary><c>{update, installable, current, releasePage}</c>. Блокирует.</summary>
    public CoreResult CheckUpdate() => Take(lampa_update_check(_handle, out var result), result);

    /// <summary>
    /// Скачивает показанный пользователю выпуск и проверяет подпись: <c>{path}</c> либо
    /// <c>{changed, installable}</c>, если выпуск успел смениться. <paramref name="progress"/>
    /// получает (скачано, всего или 0) в фоновом потоке. Блокирует.
    /// </summary>
    public CoreResult DownloadUpdate(string reviewedJson, Action<ulong, ulong> progress)
    {
        ProgressCallback callback = (received, total, _) =>
        {
            try
            {
                progress(received, total);
            }
            catch (Exception)
            {
                // Исключение не должно уйти в Rust.
            }
        };
        var done = Take(lampa_update_download(_handle, reviewedJson, callback, IntPtr.Zero, out var result), result);
        GC.KeepAlive(callback);
        return done;
    }
}

/// <summary>Итог вызова: <see cref="Text"/> — JSON при успехе, иначе текст ошибки.</summary>
internal readonly record struct CoreResult(bool Ok, string Text);
