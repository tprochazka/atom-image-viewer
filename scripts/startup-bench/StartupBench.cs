using System;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Imaging;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Forms;
public sealed class StartupTrial
{
    public long launchQpc;
    public long beforeLaunchBeginQpc, beforeLaunchEndQpc;
    public long qpcFrequency;
    public int processId;
    public string status;
    public double? recognizableStartMs, recognizableEndMs, readyStartMs, readyEndMs;
    public double captureMeanMs, cadenceMeanMs;
    public int captures;
    public uint windowDpi;
    public string captureVisibilityGuard;
    public uint readyForegroundPid, lastForegroundPid;
    public int capturedWithoutForeground;
    public string error;
}
public static class StartupBench
{
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern uint GetDpiForWindow(IntPtr h);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point point);
    [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr value);
    [DllImport("user32.dll")] static extern bool SetProcessDPIAware();
    [DllImport("gdi32.dll", CharSet = CharSet.Auto)] static extern IntPtr CreateDC(string driver, string device, string output, IntPtr data);
    [DllImport("gdi32.dll")] static extern int GetDeviceCaps(IntPtr dc, int index);
    [DllImport("gdi32.dll")] static extern bool DeleteDC(IntPtr dc);
    public static string InitializeDpi()
    {
        try
        {
            if (SetProcessDpiAwarenessContext(new IntPtr(-4))) return "per-monitor-v2";
        }
        catch (EntryPointNotFoundException)
        {
        }
        try
        {
            if (SetProcessDPIAware()) return "system";
        }
        catch (EntryPointNotFoundException)
        {
        }
        return "already-set-or-unavailable";
    }
    public static int PrimaryRefresh()
    {
        var dc = CreateDC("DISPLAY", Screen.PrimaryScreen.DeviceName, null, IntPtr.Zero);
        if (dc == IntPtr.Zero) return 0;
        try
        {
            return GetDeviceCaps(dc, 116);
        }
        finally
        {
            DeleteDC(dc);
        }
    }
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    static readonly int[,] colors = {
        {255, 0, 0}, {0, 255, 0}, {0, 0, 255},
        {0, 255, 255}, {255, 0, 255}, {255, 255, 0}
    };
    static uint rng = 0x12345678;
    static int Noise()
    {
        rng ^= rng << 13;
        rng ^= rng >> 17;
        rng ^= rng << 5;
        return (int)(rng % 31) - 15;
    }
    static byte Clamp(int x)
    {
        return (byte)Math.Max(0, Math.Min(255, x));
    }
    public static void Fixtures(string dir)
    {
        Directory.CreateDirectory(dir);
        rng = 0x12345678;
        using (var b = new Bitmap(4000, 3000, PixelFormat.Format24bppRgb))
        {
            var rect = new Rectangle(0, 0, b.Width, b.Height);
            var data = b.LockBits(rect, ImageLockMode.WriteOnly, b.PixelFormat);
            try
            {
                int stride = data.Stride;
                byte[] row = new byte[Math.Abs(stride)];
                for (int y = 0; y < 3000; y++)
                {
                    for (int x = 0; x < 4000; x++)
                    {
                        int i = (y / 1500) * 3 + Math.Min(2, x * 3 / 4000);
                        int p = x * 3;
                        row[p] = Clamp(colors[i, 2] + Noise());
                        row[p + 1] = Clamp(colors[i, 1] + Noise());
                        row[p + 2] = Clamp(colors[i, 0] + Noise());
                    }
                    Marshal.Copy(row, 0, IntPtr.Add(data.Scan0, y * stride), row.Length);
                }
            }
            finally
            {
                b.UnlockBits(data);
            }
            b.Save(Path.Combine(dir, "fixture.png"), ImageFormat.Png);
            ImageCodecInfo codec = null;
            foreach (var c in ImageCodecInfo.GetImageEncoders()) if (c.FormatID == ImageFormat.Jpeg.Guid) codec = c;
            using (var ep = new EncoderParameters(1))
            {
                ep.Param[0] = new EncoderParameter(System.Drawing.Imaging.Encoder.Quality, 90L);
                b.Save(Path.Combine(dir, "fixture.jpg"), codec, ep);
            }
        }
    }
    // Centered regression removes a constant UI background; residual rejects wrong patterns.
    public static double CalculateSignature(double[,] samples)
    {
        double em = 0, om = 0;
        for (int i = 0; i < 6; i++) for (int c = 0; c < 3; c++)
            {
                em += colors[i, c];
                om += samples[i, c];
            }
        em /= 18;
        om /= 18;
        double cov = 0, var = 0;
        for (int i = 0; i < 6; i++) for (int c = 0; c < 3; c++)
            {
                double e = colors[i, c] - em;
                cov += e * (samples[i, c] - om);
                var += e * e;
            }
        double a = cov / var;
        if (a <= 0) return 0;
        double sum = 0;
        for (int i = 0; i < 6; i++) for (int c = 0; c < 3; c++)
            {
                double d = samples[i, c] - (om + a * (colors[i, c] - em));
                sum += d * d;
            }
        return Math.Sqrt(sum / 18) <= Math.Max(3, a * 35) ? a : 0;
    }
    public static void SelfTest(string fixtures)
    {
        var ownershipTestImage = new Rectangle(100, 200, 1200, 900);
        if (!AllProbePointsOwned(ownershipTestImage, 42, delegate(int x, int y) { return 42; }))
            throw new Exception("probe ownership rejected matching PID");
        int foreignX = (int)(ownershipTestImage.Left + ownershipTestImage.Width * .5 / 3) - 2;
        int foreignY = (int)(ownershipTestImage.Top + ownershipTestImage.Height * .5 / 2) - 2;
        if (AllProbePointsOwned(ownershipTestImage, 42, delegate(int x, int y) { return x == foreignX && y == foreignY ? 99u : 42u; }))
            throw new Exception("probe ownership accepted foreign corner");
        var callbackTrial = new StartupTrial();
        bool called = false;
        InvokeBeforeLaunch(callbackTrial, delegate { called = true; });
        if (!called || callbackTrial.beforeLaunchBeginQpc == 0 || callbackTrial.beforeLaunchEndQpc < callbackTrial.beforeLaunchBeginQpc)
            throw new Exception("before-launch callback timing failed");
        var failedCallbackTrial = new StartupTrial();
        bool propagated = false;
        try { InvokeBeforeLaunch(failedCallbackTrial, delegate { throw new InvalidOperationException(); }); }
        catch (InvalidOperationException) { propagated = true; }
        if (!propagated || failedCallbackTrial.beforeLaunchBeginQpc == 0 || failedCallbackTrial.beforeLaunchEndQpc < failedCallbackTrial.beforeLaunchBeginQpc)
            throw new Exception("before-launch callback failure handling failed");
        var absentCallbackTrial = new StartupTrial();
        InvokeBeforeLaunch(absentCallbackTrial, null);
        if (absentCallbackTrial.beforeLaunchBeginQpc != 0 || absentCallbackTrial.beforeLaunchEndQpc != 0)
            throw new Exception("absent callback timing failed");
        foreach (double a in new double[] { 1, .1, .95 }
)
        {
            using (var b = new Bitmap(6, 1))
            {
                for (int i = 0; i < 6; i++) b.SetPixel(i, 0, Color.FromArgb((int)(colors[i, 0] * a), (int)(colors[i, 1] * a), (int)(colors[i, 2] * a)));
                var s = BitmapSamples(b);
                if (Math.Abs(CalculateSignature(s) - a) > .005) throw new Exception("fade regression");
            }
        }
        foreach (int v in new int[] { 0, 128 }
)
        {
            using (var b = new Bitmap(6, 1))
            {
                using (var g = Graphics.FromImage(b)) g.Clear(Color.FromArgb(v, v, v));
                if (CalculateSignature(BitmapSamples(b)) != 0) throw new Exception("constant accepted");
            }
        }
        using (var b = new Bitmap(6, 1))
        {
            for (int i = 0; i < 6; i++) b.SetPixel(i, 0, Color.FromArgb(colors[(i + 1) % 6, 0], colors[(i + 1) % 6, 1], colors[(i + 1) % 6, 2]));
            if (CalculateSignature(BitmapSamples(b)) != 0) throw new Exception("wrong pattern accepted");
        }
        foreach (string name in new string[] { "fixture.png", "fixture.jpg" }
) using (var b = new Bitmap(Path.Combine(fixtures, name)))
            {
                if (CalculateSignature(ReadSamples(b, new Rectangle(0, 0, b.Width, b.Height), 0, 0)) < .90) throw new Exception("fixture probe detection failed: " + name);
            }
    }
    static double[,] BitmapSamples(Bitmap b)
    {
        var s = new double[6, 3];
        for (int i = 0; i < 6; i++)
        {
            var p = b.GetPixel(i, 0);
            s[i, 0] = p.R;
            s[i, 1] = p.G;
            s[i, 2] = p.B;
        }
        return s;
    }
    // Coordinates are expressed in the fitted image's source coordinate space.
    static double[,] ReadSamples(Bitmap bitmap, Rectangle image, int offsetX, int offsetY)
    {
        var s = new double[6, 3];
        for (int i = 0; i < 6; i++)
        {
            int x = (int)(image.Left + image.Width * ((i % 3) + .5) / 3) - offsetX, y = (int)(image.Top + image.Height * ((i / 3) + .5) / 2) - offsetY;
            for (int dy = -2; dy <= 2; dy++) for (int dx = -2; dx <= 2; dx++)
                {
                    var p = bitmap.GetPixel(x + dx, y + dy);
                    s[i, 0] += p.R;
                    s[i, 1] += p.G;
                    s[i, 2] += p.B;
                }
            for (int c = 0; c < 3; c++) s[i, c] /= 25;
        }
        return s;
    }
    static bool AllProbePointsOwned(Rectangle image, uint pid, Func<int, int, uint> ownerAt)
    {
        for (int i = 0; i < 6; i++)
        {
            int x = (int)(image.Left + image.Width * ((i % 3) + .5) / 3);
            int y = (int)(image.Top + image.Height * ((i / 3) + .5) / 2);
            if (ownerAt(x, y) != pid || ownerAt(x - 2, y - 2) != pid || ownerAt(x + 2, y - 2) != pid ||
                ownerAt(x - 2, y + 2) != pid || ownerAt(x + 2, y + 2) != pid) return false;
        }
        return true;
    }
    static uint ProbeOwner(int x, int y)
    {
        uint pid;
        GetWindowThreadProcessId(WindowFromPoint(new Point(x, y)), out pid);
        return pid;
    }
    static Rectangle FitImage(Rectangle screen)
    {
        int w = (int)Math.Min(screen.Width, screen.Height * 4.0 / 3.0), h = (int)(w * 3.0 / 4);
        return new Rectangle(screen.Left + (screen.Width - w) / 2, screen.Top + (screen.Height - h) / 2, w, h);
    }
    static Rectangle CreateCaptureLayout(Rectangle image)
    {
        int x1 = (int)(image.Left + image.Width * .5 / 3) - 2, x2 = (int)(image.Left + image.Width * 2.5 / 3) + 2;
        int y1 = (int)(image.Top + image.Height * .5 / 2) - 2, y2 = (int)(image.Top + image.Height * 1.5 / 2) + 2;
        return Rectangle.FromLTRB(x1, y1, x2 + 1, y2 + 1);
    }
    public static StartupTrial RunTrial(string exe, string args, string config, string metrics)
    {
        return RunTrial(exe, args, config, metrics, 0);
    }
    public static StartupTrial RunTrial(string exe, string args, string config, string metrics, int holdSeconds)
    {
        if (holdSeconds < 0 || holdSeconds > 30) throw new ArgumentOutOfRangeException("holdSeconds");
        return RunCore(exe, args, config, metrics, null, holdSeconds * 1000, null, false);
    }
    public static StartupTrial RunProfileTrial(string exe, string args, string config, string metrics, string tracePath, int holdMilliseconds)
    {
        if (holdMilliseconds < 0 || holdMilliseconds > 30000) throw new ArgumentOutOfRangeException("holdMilliseconds");
        return RunCore(exe, args, config, metrics, tracePath, holdMilliseconds, null, false);
    }
    public static StartupTrial RunPreparedTrial(string exe, string args, string config, string tracePath, int holdMilliseconds, Action beforeLaunch)
    {
        if (holdMilliseconds < 0 || holdMilliseconds > 30000) throw new ArgumentOutOfRangeException("holdMilliseconds");
        return RunCore(exe, args, config, null, tracePath, holdMilliseconds, beforeLaunch, true);
    }
    static void InvokeBeforeLaunch(StartupTrial trial, Action beforeLaunch)
    {
        if (beforeLaunch == null) return;
        trial.beforeLaunchBeginQpc = Stopwatch.GetTimestamp();
        try { beforeLaunch(); }
        finally { trial.beforeLaunchEndQpc = Stopwatch.GetTimestamp(); }
    }
    static double ElapsedMilliseconds(long started)
    {
        return (Stopwatch.GetTimestamp() - started) * (1000.0 / Stopwatch.Frequency);
    }
    static StartupTrial RunCore(string exe, string args, string config, string metrics, string tracePath, int holdMilliseconds, Action beforeLaunch, bool prepared)
    {
        var r = new StartupTrial();
        r.qpcFrequency = Stopwatch.Frequency;
        r.captureVisibilityGuard = prepared ? "probe-window-ownership" : "foreground-pid";
        Process p = null;
        double lastNeg = 0, lastReadyNeg = 0, totalCost = 0, totalCadence = 0, prevStart = 0;
        bool foregroundSeen = false;
        Bitmap bmp = null;
        Graphics graphics = null;
        try
        {
            var screen = Screen.PrimaryScreen.Bounds;
            var fitted = FitImage(screen);
            var region = CreateCaptureLayout(fitted);
            bmp = new Bitmap(region.Width, region.Height, PixelFormat.Format24bppRgb);
            graphics = Graphics.FromImage(bmp);
            var psi = new ProcessStartInfo(exe, args);
            psi.UseShellExecute = false;
            psi.WorkingDirectory = Path.GetDirectoryName(exe);
            if (!String.IsNullOrEmpty(config))
            {
                psi.EnvironmentVariables["ATOMIMAGEVIEWER_CONFIG_DIR"] = config;
                psi.EnvironmentVariables["LUMENVIEW_CONFIG_DIR"] = config;
                if (!prepared && !String.IsNullOrEmpty(metrics))
                {
                    psi.EnvironmentVariables["LUMENVIEW_METRICS"] = metrics;
                    string adapterPath = metrics + ".adapter.json";
                    if (File.Exists(adapterPath)) File.Delete(adapterPath);
                    psi.EnvironmentVariables["LUMENVIEW_ADAPTER_METRICS"] = adapterPath;
                }
            }
            if (prepared) psi.EnvironmentVariables.Remove("LUMENVIEW_METRICS");
            if (prepared || String.IsNullOrEmpty(config) || String.IsNullOrEmpty(metrics)) psi.EnvironmentVariables.Remove("LUMENVIEW_ADAPTER_METRICS");
            psi.EnvironmentVariables.Remove("ATOMIMAGEVIEWER_STARTUP_TRACE");
            if (!String.IsNullOrEmpty(tracePath)) psi.EnvironmentVariables["ATOMIMAGEVIEWER_STARTUP_TRACE"] = tracePath;
            InvokeBeforeLaunch(r, beforeLaunch);
            r.launchQpc = Stopwatch.GetTimestamp();
            p = Process.Start(psi);
            if (p == null) throw new Exception("Process.Start failed");
            r.processId = p.Id;
            while (ElapsedMilliseconds(r.launchQpc) < 10000)
            {
                if (p.HasExited)
                {
                    r.status = "process_exited";
                    break;
                }
                uint pid;
                GetWindowThreadProcessId(GetForegroundWindow(), out pid);
                r.lastForegroundPid = pid;
                bool eligible = prepared ? AllProbePointsOwned(fitted, (uint)p.Id, ProbeOwner) : pid == (uint)p.Id;
                if (!eligible)
                {
                    if (foregroundSeen)
                    {
                        r.status = prepared ? "probe_visibility_changed" : "foreground_changed";
                        break;
                    }
                    Thread.Sleep(5);
                    continue;
                }
                foregroundSeen = true;
                try { r.windowDpi = GetDpiForWindow(GetForegroundWindow()); }
                catch (EntryPointNotFoundException) { r.windowDpi = 0; }
                double start = ElapsedMilliseconds(r.launchQpc);
                graphics.CopyFromScreen(region.Left, region.Top, 0, 0, region.Size, CopyPixelOperation.SourceCopy);
                double[,] samples = ReadSamples(bmp, fitted, region.Left, region.Top);
                double end = ElapsedMilliseconds(r.launchQpc);
                GetWindowThreadProcessId(GetForegroundWindow(), out pid);
                r.lastForegroundPid = pid;
                if (prepared ? !AllProbePointsOwned(fitted, (uint)p.Id, ProbeOwner) : pid != (uint)p.Id)
                {
                    r.status = prepared ? "probe_ownership_changed" : "foreground_changed";
                    break;
                }
                if (pid != (uint)p.Id) r.capturedWithoutForeground++;
                r.captures++;
                totalCost += end - start;
                if (r.captures > 1) totalCadence += start - prevStart;
                prevStart = start;
                double a = CalculateSignature(samples);
                if (a >= .08 && !r.recognizableEndMs.HasValue)
                {
                    r.recognizableStartMs = lastNeg;
                    r.recognizableEndMs = end;
                }
                else if (a < .08) lastNeg = start;
                if (a >= .90)
                {
                    r.readyForegroundPid = pid;
                    r.readyStartMs = lastReadyNeg;
                    r.readyEndMs = end;
                    r.status = "valid";
                    break;
                }
                else lastReadyNeg = start;
                Thread.Sleep(5);
            }
            if (r.status == null) r.status = foregroundSeen ? "timeout" : (prepared ? "never_probe_visible" : "never_foreground");
        }
        catch (Exception e)
        {
            r.status = "error";
            r.error = e.GetType().Name;
        }
        finally
        {
            if (graphics != null) graphics.Dispose();
            if (bmp != null) bmp.Dispose();
            if (r.captures > 0) r.captureMeanMs = totalCost / r.captures;
            if (r.captures > 1) r.cadenceMeanMs = totalCadence / (r.captures - 1);
            if (p != null)
            {
                try
                {
                    if (!p.HasExited)
                    {
                        if (holdMilliseconds > 0) Thread.Sleep(holdMilliseconds);
                        if (!p.HasExited)
                        {
                            // The first frame can arrive before Process finds its
                            // main window. Retry graceful close within one budget.
                            var closeBudget = Stopwatch.StartNew();
                            while (!p.HasExited && closeBudget.ElapsedMilliseconds < 5000)
                            {
                                p.Refresh();
                                p.CloseMainWindow();
                                int remaining = Math.Max(1, 5000 - (int)closeBudget.ElapsedMilliseconds);
                                if (p.WaitForExit(Math.Min(100, remaining))) break;
                            }
                            if (!p.HasExited) r.status = "manual_close_required";
                        }
                    }
                }
                catch (Exception)
                {
                    r.status = "manual_close_required";
                }
                p.Dispose();
            }
        }
        return r;
    }
}
