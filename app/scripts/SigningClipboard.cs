using System;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Forms;

public static class SigningClipboard {
    [DllImport("user32.dll")] static extern bool OpenClipboard(IntPtr owner);
    [DllImport("user32.dll")] static extern bool CloseClipboard();
    [DllImport("user32.dll")] static extern bool EmptyClipboard();
    [DllImport("user32.dll")] static extern IntPtr GetClipboardData(uint format);
    [DllImport("user32.dll")] static extern uint GetClipboardSequenceNumber();
    [DllImport("kernel32.dll")] static extern IntPtr GlobalLock(IntPtr handle);
    [DllImport("kernel32.dll")] static extern bool GlobalUnlock(IntPtr handle);
    delegate bool Handler(uint type);
    [DllImport("kernel32.dll")] static extern bool SetConsoleCtrlHandler(Handler handler, bool add);
    static readonly Handler OnClose = delegate(uint type) { ClearOwn(); return false; };
    static string expected;
    static uint sequence;

    public static void Copy(string value) {
        var data = new DataObject();
        foreach (string format in new[]{"ExcludeClipboardContentFromMonitorProcessing",
                                        "CanIncludeInClipboardHistory","CanUploadToCloudClipboard"})
            data.SetData(format, false, new MemoryStream(new byte[4]));
        data.SetText(value, TextDataFormat.UnicodeText);
        if (!SetConsoleCtrlHandler(OnClose,true)) throw new InvalidOperationException();
        Clipboard.SetDataObject(data,true,10,100);
        sequence = GetClipboardSequenceNumber();
        expected = value;
    }

    public static void ClearOwn() {
        if (expected == null) return;
        for (int i=0; i<20; i++) {
            if (!OpenClipboard(IntPtr.Zero)) { Thread.Sleep(50); continue; }
            try {
                // Hold the clipboard open across comparison and removal.
                if (sequence != GetClipboardSequenceNumber()) return;
                var handle = GetClipboardData(13);
                var ptr = GlobalLock(handle);
                if (ptr == IntPtr.Zero) return;
                bool ours;
                try { ours = Marshal.PtrToStringUni(ptr) == expected; }
                finally { GlobalUnlock(handle); }
                if (ours && !EmptyClipboard()) throw new InvalidOperationException();
                return;
            } finally {
                CloseClipboard();
                expected = null;
            }
        }
        throw new InvalidOperationException();
    }
}
