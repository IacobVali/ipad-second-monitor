# Second Screen

Use tablets and phones as extra Windows monitors, several at once, each at its own full resolution, with the PC's
sound on the device you pick. Free and open source.

- **A monitor per device.** It appears when the device connects and disappears when it disconnects.
- **Sound where you want it.** This PC, the tablet or the phone (and the headphones paired with it). Switch any time.
- **Taps don't steal your cursor.** Tap pause or drag a volume slider on the tablet; the mouse jumps back to where it was.
- **Nothing runs unless the app does.** Quit stops everything. Starting with Windows is optional and off by default.

## What you need

- Windows 11 (or 10, 22H2) with an **NVIDIA or AMD** graphics card. Intel-only PCs are not supported.
- [Moonlight](https://moonlight-stream.org) on each device: iPad, iPhone or Android. It's free.
- The PC and the devices on the same Wi-Fi, or the devices on the PC's own hotspot.

## Set up the PC

1. Download `SecondScreen.exe` from [Releases](https://github.com/IacobVali/ipad-second-monitor/releases) and put it
   where it can stay.
2. Open it. Windows may warn about an unknown publisher, because the app isn't signed: choose **More info → Run anyway**.
3. Click **Install what's missing** and say yes to Windows. This installs the streaming engine and VB-CABLE.
4. If it still says VB-CABLE is missing, restart Windows.

## Add a device

1. In Moonlight on the device, tap **+** and type the address the app shows. On the PC's hotspot that is `192.168.137.1:48589`.
2. Moonlight shows a PIN. Type it in the app, then click **Allow**.
3. In Moonlight, open **Remote Monitor**. (**Desktop** mirrors your main screen instead.)

In Moonlight's settings, use:

| Setting | Value |
|---|---|
| Resolution | Native / full screen (a "safe area" resolution leaves black bars) |
| Frame rate | 60, or 120 if the device has a 120 Hz screen |
| Bitrate | 10-15 Mbps for each device on a laptop hotspot |
| Play audio on PC | Off |
| On-screen controls | Off |
| Touch mode | Direct touch, not trackpad |

## If something is wrong

- **Robotic or crackling sound:** the Wi-Fi is too busy. Lower the bitrate in Moonlight.
- **No sound on the device:** pick it under **Sound plays on**.
- **No sound on the PC:** pick **This PC**, or quit the app; the normal speaker comes back.
- **The device can't find the PC:** type the address yourself, and check that both are on the same network. University and
  hotel Wi-Fi often blocks devices from each other: use the PC's hotspot.
- **Black bars:** choose the device's full-screen resolution in Moonlight, then reconnect.

## Remove it

Turn off **Start with Windows**, click **Quit**, and delete `SecondScreen.exe`. In Windows **Settings → Apps**, uninstall
**Rubylight** and **VB-CABLE**.

## How it works

The app manages [Rubylight](https://github.com/RamazanKara/Rubylight), a Moonlight host written in Rust that has its own
signed virtual display driver. The app installs the official release, then replaces its main program with one
[built here](.github/workflows/engine.yml) from the same source plus [one small change](engine/live-mute.patch) that can
mute a device while it streams. Sound goes through [VB-CABLE](https://vb-audio.com/Cable/) (donationware), downloaded from
VB-Audio. Every download is checked against a fixed checksum before it runs.

Build the app with `cargo build --release` in [`app`](app).

## License

[GPL-3.0](LICENSE), like Rubylight.
