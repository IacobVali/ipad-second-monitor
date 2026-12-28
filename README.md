# Second Screen

Use tablets and phones as extra Windows monitors, several at once, each at its own full resolution, with the PC's
sound on the device you pick. Free and open source. See it on the [web page](https://second-screen.iacobvali.workers.dev).

- **A monitor per device.** It appears when the device connects and disappears when it disconnects.
- **Screens in their real size.** Tell the app how big each screen is and where it stands, and the mouse goes to it only where
  it really is, at the same speed on every screen. It can also make the text about as big on all of them.
- **Everything stays in place.** Connecting a device doesn't change your main screen or turn on a laptop screen you had off, and
  the programs you choose go back to where they were on the device.
- **Sound where you want it.** This PC, the tablet or the phone (and the headphones paired with it). Switch any time.
- **Music and volume controls.** Album cover, previous / play / next, and a volume slider for each program and the PC, on
  their own or beside the monitor. Tap a slider's icon to mute it.
- **Your own pages of buttons**, like a stream deck: open apps, websites and files, or press shortcuts on the PC. One button
  can do several things in order, with your own icon and color, and a page can show by itself with a program.
- **Timers** that count down on their button and ring where the PC's sound plays.
- **PC status page**, if you want it: processor, graphics, memory, network and battery.
- **OBS buttons** to record, stream, pause and change scenes.
- **Mute buttons, if you want them.** The microphone for every program at once, and mute and deafen for Discord and TeamSpeak 3
  while they're open. Another one locks the PC. All are off until you turn them on in the app.
- **Taps don't steal your mouse.** A tap on the tablet works like a finger on a touchscreen: the pointer stays where it is, and
  the window you were using comes back. Only title bars and menus of older programs, and programs running as
  administrator, still borrow the mouse for a moment. A switch per device turns taps off.
- **Laptop hotspot** from the app, for places where the Wi-Fi blocks devices from each other.
- **Home and Away.** Each remembers the hotspot, where the sound plays and how the controls look. Switch with one click.
- **Your setup in a file**, for another PC, or one page of it for a friend.
- **Six languages:** English, Romanian, German, French, Spanish and Italian. The app follows Windows, or choose one under **This PC**.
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

**Updating:** open the window and click **Update to …** when it shows, then **Install what's missing** if it asks. Your
devices stay paired. Versions before 0.2.3 don't have this button: click **Quit**, replace `SecondScreen.exe` and open it.
To find a new version, the app asks GitHub each time you open its window.

## Add a device

Click **Add a device** in the app. It shows a code: point the device's camera at it to get Moonlight.

1. In Moonlight on the device, tap **+** and type the address the app shows under **Add a device**. On the PC's hotspot that is `192.168.137.1:48589`.
2. Moonlight shows a PIN. Type it in the app, then click **Allow**.
3. In Moonlight, open one of these:

| Screen | What you get |
|---|---|
| **Second Display** | An extra Windows monitor |
| **Controls** | Only the music and volume controls: no extra monitor, and the PC's sound stays where it is |
| **Display + Controls** | A monitor with the controls below, above, left or right of it |

The **…** button on a device's card sets the controls' size and place, and can hide them until you tap that
edge. Changes apply the next time you open the screen.

### Your desk

Windows places screens by their pixels, so it thinks an 11 inch tablet is nearly as big as a large monitor. **Your desk** in the
app uses inches instead. Connect the device as a display first, then:

1. Check the size of each screen under **Real sizes**, from corner to corner without the frame.
2. Drag each screen to where it stands on your desk.
3. Turn on **The mouse follows your desk**. It is off until you do. Where no screen stands, the mouse stops at the edge.
4. Under **Text size**, click **Try** to see the recommended size. It goes back by itself after 15 seconds unless you keep it.

Games that hold the mouse and programs running as administrator keep Windows' own rules. Windows' own settings still show the
screens by pixels. The app treats every screen as flat and upright.

**Programs return**, also under **Your desk**, brings the windows of the programs you choose back to a device when it connects.
To set a place, move the window there once and leave it for a few seconds. Programs running as administrator can't be moved.

### Pages and sliders

Under **The controls** in the app:

- **Pages:** add up to 6 pages with buttons for apps, shortcuts, websites and files. Each page has its own grid,
  such as 4 across and 3 down. Change the page with buttons, by swiping, or
  both. All devices can show the same pages, or each its own. A shortcut goes to the window you're using on the PC, unless
  that one runs as administrator.
- **Volume sliders:** turn off the ones you don't need.
- **A button's own screen:** click the pencil next to it to change its name, color and icon (a symbol or your own picture), and
  to add up to 10 steps that run in order. After an app, add a wait before a shortcut for it.
- **Show with a program:** the page shows while that program is in front. When you leave it, the page from before comes back.
- **Switches:** **Sound here** plays the PC's sound on the device you tap, while it is open as a display. **Away** and
  **Hotspot** ask for a second tap, because they can disconnect a device that uses the PC's hotspot. They are blue while on.
  **Microphone** mutes the PC's microphones for every program, and is red while muted. It stays muted when you quit the app.
  **Window here** sends the window you're using to the device, and back with a second tap. **Laptop screen** turns it off or on.
  **Next speaker** goes through the speakers you choose under **Speakers**.
- **PC status page:** turn it on under **The controls**. It measures only while the page shows.
- **OBS:** in OBS, open **Tools → WebSocket Server Settings**, turn on **Enable WebSocket server**, then click **Connect** under
  **OBS** in the app. Its buttons work while OBS is open. Stream asks for a second tap.
- **Order:** drag a button by its grip, or use the up and down keys.
- **Shortcuts:** click **Record** and press the keys, or choose them from the list. Windows keeps Ctrl+Alt+Delete and Win+L for
  itself. Letters that American keyboards don't have show the American key's name.
- **Timer:** 1 to 180 minutes. Tap twice to stop it early, or once while it rings. Quitting the app ends it.

To switch between **Home** and **Away**, use **This PC** in the app or right-click its icon near the clock.

### Your setup in a file

**Your setup** on the main screen saves your pages, buttons, pictures and settings in one file, and opens it again on this or
another PC. To give a friend one page, click the share symbol next to its name; they open it with **Open a file**. The app shows
what the buttons do before it adds them: only accept files from people you trust, because buttons can start programs.

Discord's ID and secret and the pairing of your devices are never in the file. The addresses of files that buttons open are,
and those can contain your Windows user name. The file with your whole setup also has your devices' names.

### Extra buttons

Turn them on under **Extra buttons in the controls**; they show at once.

- **Discord** needs a key for each button, once: in Discord's **Settings → Keybinds**, add **Toggle Mute**, click
  **Record Keybind**, and tap the Discord microphone on your device. Do the same with **Toggle Deafen** and the headphones.
  To also see when you're muted, connect the app to Discord under **Set up Discord**. Discord tells that only to an
  application of your own, which is free: the app shows the steps. Its ID and secret are saved only on your PC.
- **TeamSpeak 3** needs nothing else: its buttons work while you're on a server and show what's muted. If they stay grey there,
  turn on **ClientQuery** in TeamSpeak's **Tools → Options → Addons**.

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

- **Robotic or crackling sound:** the Wi-Fi is too busy. Open the device as a display and click **…**, then **Test sound**: you say how it sounds,
  and the app finds a bitrate that works and remembers it.
- **The sound is too quiet:** drag the slider with the speaker icon up. It is the PC's own volume.
- **No sound on the device:** pick it under **Sound plays on**.
- **No sound on the PC:** pick **This PC**, or quit the app; the normal speaker comes back.
- **The device can't find the PC:** type the address yourself, and check that both are on the same network. University and
  hotel Wi-Fi often blocks devices from each other: turn on **Laptop hotspot** and connect the device to it.
- **Black bars:** choose the device's full-screen resolution in Moonlight, then reconnect.

## Remove it

Turn off **Start with Windows**, click **Quit**, and delete `SecondScreen.exe`. In Windows **Settings → Apps**, uninstall
**Rubylight** and **VB-CABLE**.

## How it works

The app manages [Rubylight](https://github.com/RamazanKara/Rubylight), a Moonlight host written in Rust that has its own
signed virtual display driver. The app installs the official release, then replaces its main program with one
[built here](.github/workflows/engine.yml) from the same source plus [one patch](engine/second-screen.patch) for the
controls and the sound ([what it changes](engine/README.md)). Sound goes through [VB-CABLE](https://vb-audio.com/Cable/) (donationware), downloaded from
VB-Audio. Each of these downloads is checked against a fixed checksum before it runs; an update of the app itself is
checked against the checksum GitHub lists for it.

Build the app with `cargo build --release` in [`app`](app).

## License

[GPL-3.0](LICENSE), like Rubylight.
