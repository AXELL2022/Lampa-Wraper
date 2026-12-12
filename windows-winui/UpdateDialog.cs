using System;
using System.Runtime.InteropServices;
using System.Threading;
using System.Threading.Tasks;

namespace Lampa.WinUI;

/// <summary>
/// Системное окно сообщения (TaskDialog) со своими подписями кнопок. Диалоги XAML не подходят:
/// они рисуются под окном WebView2.
/// </summary>
internal static class UpdateDialog
{
    private const string Title = "Обновление Lampa";
    private const int IdCancel = 2, IdAccept = 100;
    private const int TDCBF_OK_BUTTON = 1;
    private const uint TDF_ALLOW_DIALOG_CANCELLATION = 0x8, TDF_POSITION_RELATIVE_TO_WINDOW = 0x1000,
        TDF_SIZE_TO_CONTENT = 0x01000000;
    private static readonly IntPtr InformationIcon = new(0xFFFD), ErrorIcon = new(0xFFFE);

    // commctrl.h объявляет обе структуры с выравниванием 1.
    [StructLayout(LayoutKind.Sequential, Pack = 1, CharSet = CharSet.Unicode)]
    private struct TaskDialogButton
    {
        public int Id;
        public IntPtr Text;
    }

    [StructLayout(LayoutKind.Sequential, Pack = 1, CharSet = CharSet.Unicode)]
    private struct TaskDialogConfig
    {
        public uint Size;
        public IntPtr Parent;
        public IntPtr Instance;
        public uint Flags;
        public int CommonButtons;
        [MarshalAs(UnmanagedType.LPWStr)] public string WindowTitle;
        public IntPtr MainIcon;
        [MarshalAs(UnmanagedType.LPWStr)] public string? MainInstruction;
        [MarshalAs(UnmanagedType.LPWStr)] public string Content;
        public uint ButtonCount;
        public IntPtr Buttons;
        public int DefaultButton;
        public uint RadioButtonCount;
        public IntPtr RadioButtons;
        public int DefaultRadioButton;
        public IntPtr VerificationText;
        public IntPtr ExpandedInformation;
        public IntPtr ExpandedControlText;
        public IntPtr CollapsedControlText;
        public IntPtr FooterIcon;
        public IntPtr Footer;
        public IntPtr Callback;
        public IntPtr CallbackData;
        public uint Width;
    }

    [DllImport("comctl32.dll", CharSet = CharSet.Unicode)]
    private static extern int TaskDialogIndirect(ref TaskDialogConfig config, out int button, IntPtr radio,
        IntPtr verification);

    public static Task Info(IntPtr owner, string text) => Show(owner, InformationIcon, null, text, null, null);

    public static Task Error(IntPtr owner, string text) => Show(owner, ErrorIcon, null, text, null, null);

    /// <summary>true — нажата кнопка <paramref name="accept"/>.</summary>
    public static Task<bool> Ask(IntPtr owner, string heading, string text, string accept, string later) =>
        Show(owner, InformationIcon, heading, text, accept, later);

    /// <summary>
    /// Окно живёт в своём потоке: вложенный цикл сообщений внутри обработчика DispatcherQueue
    /// остановил бы очередь, а с ней ответы странице.
    /// </summary>
    private static Task<bool> Show(IntPtr owner, IntPtr icon, string? heading, string text, string? accept,
        string? later)
    {
        var done = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
        var thread = new Thread(() =>
        {
            try
            {
                done.SetResult(ShowHere(owner, icon, heading, text, accept, later));
            }
            catch (Exception ex)
            {
                done.SetException(ex);
            }
        })
        { IsBackground = true };
        thread.SetApartmentState(ApartmentState.STA);
        thread.Start();
        return done.Task;
    }

    private static bool ShowHere(IntPtr owner, IntPtr icon, string? heading, string text, string? accept,
        string? later)
    {
        var size = Marshal.SizeOf<TaskDialogButton>();
        var buttons = Marshal.AllocHGlobal(size * 2);
        var acceptText = Marshal.StringToHGlobalUni(accept);
        var laterText = Marshal.StringToHGlobalUni(later);
        try
        {
            var config = new TaskDialogConfig
            {
                Size = (uint)Marshal.SizeOf<TaskDialogConfig>(),
                Parent = owner,
                Flags = TDF_ALLOW_DIALOG_CANCELLATION | TDF_SIZE_TO_CONTENT |
                    (owner == IntPtr.Zero ? 0 : TDF_POSITION_RELATIVE_TO_WINDOW),
                WindowTitle = Title,
                MainIcon = icon,
                MainInstruction = heading,
                Content = text,
            };
            if (accept is null)
            {
                config.CommonButtons = TDCBF_OK_BUTTON;
            }
            else
            {
                Marshal.StructureToPtr(new TaskDialogButton { Id = IdAccept, Text = acceptText }, buttons, false);
                Marshal.StructureToPtr(new TaskDialogButton { Id = IdCancel, Text = laterText }, buttons + size, false);
                config.Buttons = buttons;
                config.ButtonCount = 2;
                config.DefaultButton = IdAccept;
            }
            Marshal.ThrowExceptionForHR(TaskDialogIndirect(ref config, out var pressed, IntPtr.Zero, IntPtr.Zero));
            return pressed == IdAccept;
        }
        finally
        {
            Marshal.FreeHGlobal(buttons);
            Marshal.FreeHGlobal(acceptText);
            Marshal.FreeHGlobal(laterText);
        }
    }
}
