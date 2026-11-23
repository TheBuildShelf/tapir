# Prismcap

A fast, clean capture-card recorder and streamer for **every Elgato card**: Game Capture HD60 S / S+ / X / Pro, 4K60 S+ / Pro / X and Cam Link 4K. It uses Windows' own video pipeline (Media Foundation), so there is nothing extra to install, and it works with any other card that shows up as a standard Windows camera too.

Free and open source (MIT). Windows 10/11, 64-bit.

## Features

- **Live preview** with a persistent dashboard: Record, Stream, Library and Settings tabs next to the picture
- **Any card, any mode**: pick the device and resolution / frame rate, or leave it on Automatic (1080p, best frame rate)
- **Recording** to MP4 (H.264 or HEVC), 4 to 100 Mbps, optional half frame rate, crash-safe MP4, separate mic file, automatic new file every N minutes, pause and resume
- **Instant replay**: a rolling buffer that saves the last 10 to 300 seconds on a hotkey, without re-encoding
- **Screenshots** to PNG
- **Live streaming** to Twitch, YouTube, Facebook, TikTok or any RTMP/RTMPS server, with a vertical 720p / 1080p mode (fill, fit or square framing, shown live on the preview) for phones
- **Audio mixer**: hear your game, mix in a microphone with its own level, mute either, optional separate mic recording
- **Library** with thumbnails, play, show in folder, delete and instant lossless trim
- **Global hotkeys** that work inside games (F9 record, F10 screenshot, F8 replay, F7 pause, F6 mic mute by default; all changeable)
- Digital zoom and pan, dark and light theme with accent colours, always-on-top, start with Windows, update notice

## Install

Download `Prismcap-Setup.exe` (installer) or `prismcap.exe` (portable) from the [Releases](https://github.com/TheBuildShelf/prismcap/releases) page.

Close Elgato's own software (Game Capture HD / 4K Capture Utility) before you start Prismcap: only one app can use the card at a time.

## Streaming notes

- Paste the stream key with the **Paste** button. Twitch, YouTube and Facebook addresses are built in.
- **TikTok**: copy the **Server URL** and **Stream key** from TikTok LIVE Studio (or the LIVE setup page) into the TikTok tab. The key is single-use, so get a fresh pair for every live.
- **Auto** encoder uses the software encoder first. Some AMD GPUs write streams that look green on the server; if your GPU works, you can pick **GPU** to save CPU.
- If you see dropped frames, lower the bitrate, use the **30 fps** mode, or the software encoder.

## Troubleshooting

Logs are in `%APPDATA%\Prismcap\prismcap.log` (Settings > Open log folder). Please attach the log to bug reports; it lists every mode your card offers and recording statistics.

## Building

```
cargo build --release -p prismcap
```

The workspace has two crates: `engine` (Windows capture, encoding and streaming; compiles to a stub on other systems) and `app` (the egui interface).

## License

MIT
