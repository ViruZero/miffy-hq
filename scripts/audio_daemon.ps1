Add-Type -ReferencedAssemblies @("PresentationCore", "WindowsBase") -TypeDefinition @"
using System;
using System.Globalization;
using System.Threading;
using System.Windows.Media;
using System.Windows.Threading;

public class MiffyAudioHost {
    private static MediaPlayer player;
    private static Dispatcher disp;
    private static bool loopEnabled = true;

    public static void Run() {
        disp = Dispatcher.CurrentDispatcher;
        player = new MediaPlayer();
        player.Volume = 0.7;
        player.MediaEnded += (s, e) => {
            if (loopEnabled) {
                player.Position = TimeSpan.Zero;
                player.Play();
            }
        };
        player.MediaOpened += (s, e) => {
            Console.WriteLine("OK:Playing");
            Console.Out.Flush();
        };
        player.MediaFailed += (s, e) => {
            string msg = e.ErrorException != null ? e.ErrorException.Message : "Stream failed";
            Console.WriteLine("ERR:" + msg);
            Console.Out.Flush();
        };

        Thread reader = new Thread(() => {
            string line;
            while ((line = Console.ReadLine()) != null) {
                string cmd = line;
                disp.BeginInvoke((Action)(() => Handle(cmd)));
            }
            disp.BeginInvoke((Action)(() => {
                player.Stop();
                player.Close();
                disp.InvokeShutdown();
            }));
        });
        reader.IsBackground = true;
        reader.Start();
        Dispatcher.Run();
    }

    private static void Handle(string line) {
        try {
            if (line.StartsWith("PLAY|")) {
                var parts = line.Split('|');
                if (parts.Length >= 4) {
                    double vol;
                    if (double.TryParse(parts[2], NumberStyles.Any, CultureInfo.InvariantCulture, out vol)) {
                        player.Volume = Math.Max(0.0, Math.Min(1.0, vol));
                    }
                    loopEnabled = parts[3] == "1";
                    player.Stop();
                    player.Open(new Uri(parts[1]));
                    player.Play();
                }
            } else if (line == "PAUSE") {
                player.Pause();
            } else if (line == "RESUME") {
                player.Play();
            } else if (line == "STOP") {
                player.Stop();
            } else if (line.StartsWith("VOL|")) {
                double vol;
                if (double.TryParse(line.Substring(4), NumberStyles.Any, CultureInfo.InvariantCulture, out vol)) {
                    player.Volume = Math.Max(0.0, Math.Min(1.0, vol));
                }
            } else if (line.StartsWith("LOOP|")) {
                loopEnabled = line.Substring(5) == "1";
            } else if (line == "QUIT") {
                player.Stop();
                player.Close();
                disp.InvokeShutdown();
            }
        } catch (Exception ex) {
            Console.WriteLine("ERR:" + ex.Message);
            Console.Out.Flush();
        }
    }
}
"@

[MiffyAudioHost]::Run()
