# Use an iPad / iPhone as a second Windows monitor (with sound)

Turns an iPad or iPhone into a real **extra monitor** for a Windows PC: the device's native resolution, 60/120 Hz, and **Windows sound playing on the iPad** (or AirPods connected to it). Free and open-source tools only.

| Piece | What it does |
|---|---|
| **Virtual Display Driver** | Adds a fake monitor to Windows at the iPad's exact resolution |
| **VB-CABLE** | Fake speaker, so sound goes to the iPad instead of the PC |
| **Sunshine** (PC) | Streams that monitor and the sound |
| **Moonlight** (iPad/iPhone) | Shows the stream, sends touch back |

Time: ~20 minutes. You need admin rights on the PC (click **Yes** on the prompts).

---

## Part 1: PC setup (once)

### 1. Find your device's resolution

| Device | Resolution | Hz |
|---|---|---|
| iPad Air 11" (M2/M3) | 2360 × 1640 | 60 |
| iPad Air 13" (M2/M3) | 2732 × 2048 | 60 |
| iPad 10th gen / A16 | 2360 × 1640 | 60 |
| iPad mini (6th/7th) | 2266 × 1488 | 60 |
| iPad Pro 11" (M4) | 2420 × 1668 | 120 |
| iPad Pro 13" (M4) | 2752 × 2064 | 120 |
| iPad Pro 11" (older) | 2388 × 1668 | 120 |
| iPad Pro 12.9" (older) | 2732 × 2048 | 120 |
| iPhone 15 / 16 | 2556 × 1179 | 60 |
| iPhone 15 Pro / 16 Pro | 2556 × 1179 / 2622 × 1206 | 120 |

Not listed? Search "*your model* tech specs" on apple.com. **60 Hz** unless it says ProMotion.

### 2. Install Sunshine and the display driver tool

Open **PowerShell** (Start menu → type `powershell`) and run:

```powershell
winget install --id LizardByte.Sunshine -e
winget install --id VirtualDrivers.Virtual-Display-Driver -e
```

### 3. Set the virtual monitor's resolution

1. Create the folder `C:\VirtualDisplayDriver`.
2. Copy `vdd_settings.xml` into it from:
   `%LOCALAPPDATA%\Microsoft\WinGet\Packages\VirtualDrivers.Virtual-Display-Driver_Microsoft.Winget.Source_8wekyb3d8bbwe\SignedDrivers\x86\VDD\`
   (paste that path into the File Explorer address bar)
3. Open `C:\VirtualDisplayDriver\vdd_settings.xml` in Notepad and make two changes:
   - Directly under `<resolutions>`, add your device (example for iPad Air 11"):
     ```xml
     <resolution>
         <width>2360</width>
         <height>1640</height>
         <refresh_rate>60</refresh_rate>
     </resolution>
     ```
   - **Laptops with two GPUs (Intel + NVIDIA/AMD):** change `<friendlyname>default</friendlyname>` to your dedicated GPU's exact name, e.g. `<friendlyname>NVIDIA GeForce RTX 3050 Ti Laptop GPU</friendlyname>` (find it in Device Manager → Display adapters). This lets Sunshine use the fast GPU encoder.
4. Save.

### 4. Install the display driver

1. Start menu → **VDD Control** → click **Install Driver** → Yes.
2. Check: **Device Manager → Display adapters** should list **Virtual Display Driver**.
   - If it's missing, run this in an **admin** PowerShell:
     ```powershell
     $p="$env:LOCALAPPDATA\Microsoft\WinGet\Packages\VirtualDrivers.Virtual-Display-Driver_Microsoft.Winget.Source_8wekyb3d8bbwe"
     & "$p\Dependencies\devcon.exe" install "$p\SignedDrivers\x86\VDD\MttVDD.inf" Root\MttVDD
     ```
3. Press **Win + P** → **Extend**.
4. **Settings → System → Display:** you should see a second monitor. Click it and check it shows your device's resolution. Drag it to where the iPad sits.

> ⚠️ Don't install the **Virtual Audio Driver** from VDD Control. Windows blocks it (error 52). Use VB-CABLE below instead.

### 5. Install VB-CABLE (the fake speaker)

1. Download from **https://vb-audio.com/Cable/** → "VBCABLE_Driver_Pack" (Windows).
2. Extract the zip → right-click **VBCABLE_Setup_x64.exe** → **Run as administrator** → **Install Driver**.
3. **Restart the PC.**

### 6. Configure Sunshine

1. Open **https://localhost:47990** in a browser. If there's a certificate warning, choose Advanced → Continue (it's your own PC).
2. Create a username and password.
3. **Configuration → Audio/Video:**
   - **Virtual Sink:** `CABLE Input (VB-Audio Virtual Cable)`
   - **Display / Output Name:** pick the **virtual monitor** (the one with your iPad's resolution, *not* your main screen)
4. **Save** → **Apply** (Sunshine restarts).

### 7. Connection: laptop hotspot (recommended)

Uni and public Wi‑Fi often block devices from seeing each other, so let the PC make its own network:

1. **Settings → Network & internet → Mobile hotspot** → turn **on**. Note the network name and password.
2. On the same page, turn **Power saving off** (otherwise it shuts off when idle).
3. The PC's address on the hotspot is **192.168.137.1**.

*(At home on the same Wi‑Fi as the PC, you can skip this. For a real cable on a Wi‑Fi-only iPad: a USB‑C Ethernet adapter on the iPad plus an Ethernet cable to the PC. A plain USB‑C cable only works on cellular iPads/iPhones via Personal Hotspot.)*

---

## Part 2: iPad / iPhone setup (once per device)

1. Join the PC's **hotspot** (Settings → Wi‑Fi).
2. Install **Moonlight Game Streaming** from the App Store.
3. Open Moonlight → **Settings** (gear):
   - **Resolution:** your device's resolution (or Native)
   - **Frame rate:** 60 (or 120 for ProMotion devices)
   - **Video codec:** HEVC
   - **Bitrate:** 40–80 Mbps
   - **Play audio on PC:** **Off**
   - **On-Screen Controls:** **Off** (otherwise game buttons cover the screen)
   - **Touch mode:** your choice (direct touch or trackpad)
4. Back on the main screen, tap your PC. If it doesn't show up, tap **+** and enter `192.168.137.1`.
5. A PIN appears. On the PC, enter it at **https://localhost:47990** → **PIN** tab.
6. Tap the PC → **Desktop**. Done.

## Daily use

1. PC: turn on the hotspot.
2. iPad: join the hotspot → Moonlight → PC → **Desktop**.
3. Drag windows off the right edge of your main screen onto the iPad.
4. To disconnect: three-finger tap → **Quit**.

## Troubleshooting

| Problem | Fix |
|---|---|
| Game buttons on the iPad screen | Moonlight Settings → On-Screen Controls → **Off** |
| iPad shows only wallpaper | Normal: it's an *extended* screen. Drag a window onto it. |
| Moonlight can't find the PC | Use the hotspot; add the PC manually as `192.168.137.1` |
| YouTube / a browser says "offline" right after connecting | The sound device switched. Reload the tab, or restart the browser. Tip: connect first, then open YouTube. |
| PC has no sound after streaming | Taskbar sound icon → pick your normal speakers |
| Streams the wrong screen | Sunshine → Audio/Video → pick the virtual monitor again → Save/Apply |
| Sound still plays on the PC | Moonlight "Play audio on PC" must be off; Sunshine Virtual Sink must be CABLE Input |
| Stuttering | Lower the Moonlight bitrate, or move closer to the PC |
| AirPods mic doesn't reach the PC | Not supported by Moonlight; connect a mic to the PC directly |
