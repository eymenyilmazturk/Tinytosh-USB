# Tinytosh USB

**The Tinytosh desk display, running over a single USB cable.**

Tinytosh USB is a fork of [**Tinytosh**](https://github.com/VladimirGitsarev/Tinytosh) by
[Uladzimir Hitsarau (@VladimirGitsarev)](https://github.com/VladimirGitsarev), a tiny classic-Macintosh-style desk display
built from an ESP32-C3 and a 128x64 OLED. The original fetches its data over Wi-Fi and is set up from a web panel. This
fork removes Wi-Fi completely: a Windows app fetches everything, sends it down the USB cable, and controls every setting.

> All the hardware, the case, the screen designs and the original firmware are Uladzimir's work. See the
> [project page](https://vladimirgitsarev.github.io/Tinytosh/) and the [original repository](https://github.com/VladimirGitsarev/Tinytosh)
> to build the device and print the case.

![The Tinytosh PC app: a live copy of the display on the left and every screen, drawn by the device itself, on the right](docs/app.jpg)

```
Internet  <-->  Tinytosh PC app (Windows)  <-- USB cable -->  ESP32-C3 + OLED + touch sensor
```

## Why this fork

Tinytosh needs a Wi-Fi network it can reach. Where that is a problem, such as a school or office network with a login page,
or no Wi-Fi at all, the display cannot get its data. Tinytosh USB uses the computer it is plugged into instead, and that
also lets it show what the computer is doing: music, games, videos and system load.

## What is new

### On the display

| | |
|---|---|
| **Flip clock with a real split-flap animation.** The top half of the old card folds down, then the new bottom half opens. | ![Flip clock animation](docs/flip-clock.gif) |

- **Four clock faces:** classic, seven-segment digital, flip and a retro Mac window.

  ![Classic, digital, flip and retro Mac clock faces](docs/clock-faces.png)

- **Game screen:** frames per second, processor, graphics card load and temperature, and the name of the game. It opens by
  itself when a game starts.
- **Video screen:** the time, the title and a timeline with the time played and left. It opens by itself when a film or
  video plays in a browser or player.
- **Music visualizer:** six styles that react to whatever the PC plays. It can open by itself when music starts.
- **Hello:** the classic Macintosh greeting, kept on screen until you touch the button.

  ![Game, video and hello screens](docs/game-video-hello.png)

- **Back to where you were:** when a game, video or song that opened its screen ends, Tinytosh goes back to the screen it was
  showing before.
- **The touch button can be turned off**, for a display that sits where it gets bumped.

All images above are pixels taken from a real Tinytosh.

### In the app

- **Live view:** the left side shows the exact pixels of the real display.
- **Every screen at a glance:** each one is drawn by the device itself. Click one to show it on Tinytosh.
- **Preview before saving:** change any setting and the preview updates at once. **Show on Tinytosh** saves and shows it.
- **Status page** that checks every online service the screens use.
- Installs like any Windows app, starts with Windows if you want, and lives in the tray.

## What you need

| Part | Pin | ESP32-C3 SuperMini |
|---|---|---|
| SSD1306 OLED, 128x64, I2C | SDA | GPIO 8 |
| | SCK/SCL | GPIO 9 |
| TTP223 touch sensor | I/O | GPIO 10 |
| Both | VCC, GND | 3.3V, GND |

This is the same wiring as the original. You also need a USB cable that carries data; charge-only cables do not work. The
3D-printed case is in the [original project](https://github.com/VladimirGitsarev/Tinytosh).

## Install

Download both files from **[Releases](../../releases)**.

1. **Firmware.** Open [esptool-js](https://espressif.github.io/esptool-js/) in Chrome or Edge, connect the board, and write
   `TinytoshUSB-3.2.0.bin` to address `0x0`. This erases the settings on the board. If the board does not show up, hold BOOT
   while you plug it in.
2. **App.** Run `TinytoshPC_3.2.0_x64-setup.exe`. It installs for your Windows account only, needs no administrator rights,
   and adds Tinytosh PC to the Start menu. Uninstall it from **Settings > Apps** like any other app.

The installer is not signed, so Windows SmartScreen may warn you the first time: choose **More info > Run anyway**. Close the
original Tinytosh PC app first, because only one program can use the USB port.

## Use

- **Button:** tap for the next screen, double tap for the previous one, hold to stop or resume the rotation. It can be turned
  off under **Settings > Hardware**.
- Closing the window keeps the app in the tray, next to the clock. Opening it again from the Start menu brings it back.
  Tinytosh gets no new data while the app is not running.
- Turn on **Start with the computer** on the Overview page to have it always ready. Windows starts it when you sign in.
- **Frame rate in games:** Windows only lets members of the *Performance Log Users* group count frames. Click **Allow FPS**
  in the Game screen options, approve the Windows prompt, then sign out and in again. Nothing is injected into the game;
  until then the game screen shows the graphics card load instead.

## Differences from the original

| | Tinytosh | Tinytosh USB |
|---|---|---|
| Connection | Wi-Fi | USB cable to a Windows PC |
| Setup | Web panel on the device | Tinytosh PC app |
| Data | Fetched by the device | Fetched by the app and sent over USB |
| Screens | 15, including a Bambu Lab printer | 18: the printer is gone (Wi-Fi only), game, video, visualizer and hello are new |
| Clock | One face | Four faces, with a flip animation |

Removed: Wi-Fi, the web panel, mDNS and the Bambu Lab printer screen. Everything else from the original screens is kept.

## Build it yourself

**Firmware** (`firmware/`): open `firmware.ino` in the Arduino IDE with esp32 core 3.x. Board **ESP32C3 Dev Module**, USB CDC On Boot **Enabled**,
Partition Scheme **Huge APP**. Libraries: ArduinoJson 7, Adafruit SSD1306, Adafruit GFX, Adafruit BusIO, OneButton.

**App** (`windows-app/`): [Rust](https://rustup.rs), Visual Studio C++ Build Tools and Node.js. The app is built with
[Tauri 2](https://tauri.app).

```
cd windows-app
npm install
npm run tauri build
```

The installer is written to `src-tauri/target/release/bundle/nsis/`. The app is developed and tested on Windows; the
visualizer, game and video screens work only there.

The link between the app and the device is plain text lines over USB serial, described in
[`UsbLink.h`](firmware/UsbLink.h).

## Credits

- [**Tinytosh**](https://github.com/VladimirGitsarev/Tinytosh) by [Uladzimir Hitsarau](https://github.com/VladimirGitsarev):
  the device, the case, the screens and the firmware this fork is built on. [Project page](https://vladimirgitsarev.github.io/Tinytosh/).
- Weather, air quality and other data come from the same free online services the original uses; the Status page in the app
  lists them.

Released under the [MIT license](LICENSE), like the original.
