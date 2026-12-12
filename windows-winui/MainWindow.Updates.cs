using System;
using System.ComponentModel;
using System.Diagnostics;
using System.Text.Json.Nodes;
using System.Threading.Tasks;

namespace Lampa.WinUI;

/// <summary>
/// Обновление через GitHub Releases. При запуске проверка тихая, из трея — с ответом в любом
/// случае. Ядро перед загрузкой перечитывает <c>latest.json</c> (сменившийся выпуск
/// показывается снова) и отдаёт установщик только с верной подписью.
/// </summary>
public sealed partial class MainWindow
{
    /// <summary>Те же ключи, что передаёт обновление Tauri-версии: тихая установка поверх.</summary>
    private const string InstallerArgs = "/P /UPDATE";
    private const int NotesLimit = 1500;

    private bool _checkingUpdates;

    private void InitUpdates()
    {
#if !DEBUG
        var timer = DispatcherQueue.CreateTimer();
        timer.IsRepeating = false;
        timer.Interval = TimeSpan.FromSeconds(3);
        timer.Tick += (_, _) => CheckForUpdates(manual: false);
        timer.Start();
#endif
    }

    /// <summary>Окно, к которому привязывается диалог; спрятанное в трей окно не годится.</summary>
    private IntPtr DialogOwner => AppWindow.IsVisible ? _hwnd : IntPtr.Zero;

    private async void CheckForUpdates(bool manual)
    {
        if (_checkingUpdates)
        {
            if (manual)
            {
                await UpdateDialog.Info(DialogOwner, "Проверка обновлений уже идёт.");
            }
            return;
        }
        _checkingUpdates = true;
        try
        {
            await CheckAndInstallAsync(manual);
        }
        catch (Exception ex)
        {
            Debug.WriteLine($"Обновление: {ex.Message}");
            if (manual)
            {
                await UpdateDialog.Error(DialogOwner, $"Не удалось проверить обновления:\n{ex.Message}");
            }
        }
        finally
        {
            _checkingUpdates = false;
            SetTitleNote(null);
        }
    }

    private async Task CheckAndInstallAsync(bool manual)
    {
        var info = Parse(await Task.Run(_core.CheckUpdate));
        var current = info["current"]!.GetValue<string>();
        var releasePage = info["releasePage"]!.GetValue<string>();
        var update = info["update"] as JsonObject;
        var installable = info["installable"]!.GetValue<bool>();
        if (update is null)
        {
            if (manual)
            {
                await UpdateDialog.Info(DialogOwner, $"У вас последняя версия ({current}).");
            }
            return;
        }

        while (update is not null)
        {
            if (!await AskAsync(update, current, installable))
            {
                return;
            }
            if (!installable)
            {
                Process.Start(new ProcessStartInfo(releasePage) { UseShellExecute = true });
                return;
            }

            SetTitleNote("Загрузка обновления…");
            var reviewed = update.ToJsonString();
            var result = await Task.Run(() => _core.DownloadUpdate(reviewed,
                (received, total) => DispatcherQueue.TryEnqueue(() => ShowProgress(received, total))));
            SetTitleNote(null);
            if (_closed)
            {
                return;
            }
            if (!result.Ok)
            {
                // Пользователь уже согласился, поэтому молчать об ошибке нельзя и при тихой проверке.
                await UpdateDialog.Error(DialogOwner, $"Не удалось скачать обновление:\n{result.Text}");
                return;
            }
            var value = Parse(result);
            if (value["path"]?.GetValue<string>() is { } path)
            {
                await InstallAsync(path);
                return;
            }
            // Пока окно было открыто, вышел другой выпуск: показываем уже его.
            update = value["changed"] as JsonObject;
            installable = value["installable"]?.GetValue<bool>() == true;
        }
        await UpdateDialog.Info(DialogOwner, "Обновление больше не доступно.");
    }

    private static JsonObject Parse(CoreResult result) =>
        result.Ok ? JsonNode.Parse(result.Text)!.AsObject() : throw new InvalidOperationException(result.Text);

    private Task<bool> AskAsync(JsonObject update, string current, bool installable)
    {
        var notes = update["notes"]?.GetValue<string>()?.Trim() ?? "";
        if (notes.Length > NotesLimit)
        {
            notes = notes[..NotesLimit] + "…";
        }
        var question = installable
            ? "Установить сейчас? Приложение перезапустится."
            : "Установщика для этой системы в выпуске нет. Открыть страницу выпуска?";
        return UpdateDialog.Ask(
            DialogOwner,
            $"Доступна новая версия Lampa: {update["version"]!.GetValue<string>()} (у вас {current}).",
            notes.Length == 0 ? question : $"{notes}\n\n{question}",
            installable ? "Обновить" : "Открыть",
            "Позже");
    }

    private void ShowProgress(ulong received, ulong total)
    {
        if (_checkingUpdates && total > 0)
        {
            SetTitleNote($"Загрузка обновления {Math.Min(100, received * 100 / total)}%");
        }
    }

    /// <summary>Запускает проверенный установщик и выходит, чтобы он мог заменить файлы.</summary>
    private async Task InstallAsync(string path)
    {
        try
        {
            Process.Start(new ProcessStartInfo(path, InstallerArgs) { UseShellExecute = true });
        }
        catch (Win32Exception ex)
        {
            await UpdateDialog.Error(DialogOwner, $"Не удалось запустить установщик:\n{ex.Message}");
            return;
        }
        ExitApp();
    }
}
