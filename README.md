# Tinytosh USB

**The Tinytosh desk display, running over a single USB cable.**

A fork of [**Tinytosh**](https://github.com/VladimirGitsarev/Tinytosh) by
[Uladzimir Hitsarau (@VladimirGitsarev)](https://github.com/VladimirGitsarev). The original gets its data over Wi-Fi.
Here a Windows app gets the data, sends it over USB and controls every setting.

> The hardware, the case, the original screens and the original firmware are Uladzimir's work. To build the device, see
> the [project page](https://vladimirgitsarev.github.io/Tinytosh/) and the
> [original repository](https://github.com/VladimirGitsarev/Tinytosh). To print the case, get the
> [3D model on MakerWorld](https://makerworld.com/en/models/2270326-tinytosh-mini-retro-pc-smart-wifi-display-esp32#profileId-2474707).

![The Tinytosh PC app](docs/app.jpg)

## What is new

- **No Wi-Fi needed.** It works wherever your PC is online, also on networks with a login page.
- **One app for everything.** It installs the firmware, shows a live copy of the display and previews every setting.
- **Clock faces:** classic, digital, flip and retro Mac.
- **Game:** FPS, processor and graphics card.
- **Video:** title and timeline.
- **Visualizer:** six styles that move with the music.
- **Hello:** the classic Mac greeting.

The game, video and visualizer screens can open by themselves, and Tinytosh then goes back to the screen it was on.

![Clock faces](docs/clock-faces.png)
![Game, video and hello screens](docs/game-video-hello.png)
![Flip clock](docs/flip-clock.gif)

Removed: Wi-Fi, the web panel and the Bambu Lab printer screen.

## Install

1. Download `TinytoshPC_3.3.1_x64-setup.exe` from **[Releases](../../releases)** and run it.
2. Plug Tinytosh in and click **Install firmware** on the Overview page.

Later versions of the app offer to update the firmware the same way. Your settings stay, unless you turn on
**Erase Tinytosh first**.

- Windows may warn about the installer because it is not signed: choose **More info > Run anyway**.
- If Tinytosh is not found, use a USB cable that carries data, or hold BOOT while plugging it in.

## Use

- **Button:** tap for the next screen, double tap for the previous one, hold to stop the rotation. It can be turned off in
  the settings.
- Closing the window keeps the app in the tray. Turn on **Start with the computer** to always have it running.
- To see FPS in games, click **Allow FPS** in the Game screen options, then sign out of Windows and in again.

## Wiring

The same as the original, for an ESP32-C3 SuperMini:

| Part | Pin | ESP32-C3 |
|---|---|---|
| SSD1306 OLED, 128x64, I2C | SDA | GPIO 8 |
| | SCK/SCL | GPIO 9 |
| TTP223 touch sensor | I/O | GPIO 10 |
| Both | VCC, GND | 3.3V, GND |

## Build it yourself

**App** (`windows-app/`): needs [Rust](https://rustup.rs), Visual Studio C++ Build Tools and Node.js.

```
cd windows-app
npm install
npm run tauri build
```

**Firmware** (`firmware/`): Arduino IDE with esp32 core 3.x, board **ESP32C3 Dev Module**, USB CDC On Boot **Enabled**,
Partition Scheme **Huge APP**. Libraries: ArduinoJson 7, Adafruit SSD1306, Adafruit GFX, Adafruit BusIO, OneButton.

The app carries a built copy of the firmware. To replace it with yours, use **Sketch > Export Compiled Binary** and run:

```
python windows-app/src-tauri/firmware/make_image.py <firmware.ino.merged.bin> <firmware.ino.bin>
```

The USB protocol is described in [`UsbLink.h`](firmware/UsbLink.h).

## License

[MIT](LICENSE), like the original.
