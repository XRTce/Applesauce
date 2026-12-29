<p align="center">
  <img src="branding/banner.png" alt="Applesauce — A playful emulator for iOS" width="760">
</p>

# Applesauce for iOS · XRTce fork

Play supported 32-bit iPhone games on modern iPhones and iPads. The
**[no-JIT IPA](https://github.com/XRTce/Applesauce/releases/latest/download/Applesauce-NoJIT.ipa)**
uses a software ARM interpreter and the HyperHLE core. Once installed, it
can launch games without a debugger, a computer, or a jailbreak.

[Release notes and checksums](https://github.com/XRTce/Applesauce/releases) ·
[Upstream Applesauce](https://github.com/johnny901901901/Applesauce)

## Install and play

1. Download `Applesauce-NoJIT.ipa` above. The app targets iOS and iPadOS 15
   or later. Use iLoader or another signing tool to sign and sideload it.
2. Open Applesauce and import your own compatible, decrypted 32-bit game IPA.
   Use the original game file, without an ARM64 wrapper. Games are not included.
3. Start with **Resolution Scale** off. On an iPhone 17 this made a large
   difference in both games listed below. Performance varies by game and device.

The release keeps the upstream bundle identifier. Back up your library and
saves before upgrading, especially if you change signing tools or accounts.
The usual signing expiration and refresh requirements still apply.

## What changed

| Feature | Scope |
| --- | --- |
| Software ARM interpreter | The downloadable IPA runs HyperHLE without JIT. Instruction support is experimental. |
| Graphics fixes | Clips terrain and sky triangles to address blue bars and missing geometry in Gangstar 2 and Modern Combat 2. |
| Local Wi-Fi | Adds Wi-Fi detection and Bonjour match discovery for Modern Combat 2. |

These changes were developed with **Gangstar 2: Miami Vindication** (1.1.6)
and **Modern Combat 2: Black Pegasus** (1.2.6). Other 32-bit games may work.
The original development build ran both games and completed two-player
matches in iOS simulators. The backport in this fork still needs gameplay
verification on physical phones.

## Modern Combat 2 multiplayer

1. Install this build on both phones, import the same game version, and
   connect both devices to the same Wi-Fi network.
2. Turn on **Network Access** in Applesauce before launching the game.
   Allow **Local Network** when iOS asks on each phone.
3. On the host, choose **Multiplayer → Local Wi-Fi → Create Game** and start
   the map. On the other phone, choose **Find Game** and tap the host.

If the list stays empty, check the Local Network permission in iOS Settings
and reopen the multiplayer menu. Guest Wi-Fi networks may block Bonjour or
prevent devices from talking to each other. Bluetooth multiplayer and online
matchmaking are outside the scope of this fix.

## Build the no-JIT IPA

On macOS, install Xcode, Rust, CMake, and Ninja. Select the full Xcode
developer directory and run the following commands.

```sh
git clone --recurse-submodules https://github.com/XRTce/Applesauce.git
cd Applesauce
rustup target add aarch64-apple-ios
sh platform/ios/scripts/build-sdl-shared.sh iphoneos
APPLESAUCE_INTERPRETER=1 sh platform/ios/scripts/build-host.sh iphoneos Release
sh platform/ios/scripts/package-ipa.sh "$PWD/Applesauce-NoJIT.ipa"
```

Source builds default to Dynarmic when the interpreter flag is omitted.
The optional second core still requires JIT. See the [upstream build
guide](platform/ios/README.md#build-from-source) for those configurations.

## Screenshots

| Library | Settings | About |
| --- | --- | --- |
| ![Game library](platform/ios/Screenshots/library-games.png) | ![Settings](platform/ios/Screenshots/settings.png) | ![About](platform/ios/Screenshots/about.png) |

Games shown are not included and must be supplied by you.

## Credits

- [Applesauce](https://github.com/johnny901901901/Applesauce) by johnny901901901 provides the iOS host.
- The software CPU adapts the MPL-2.0 [ARM interpreter](https://github.com/moleworld-dev/touchhle-arm-interpreter/tree/c3df30cc84f64c618f0fef234b1792c8d2bafa8a).
- [touchHLE](https://github.com/touchHLE/touchHLE) — the original emulator, and the
  work this rests on entirely.
- [HyperHLE](https://github.com/HyperHLE/HyperHLE) — the compatibility fork used as
  this build's default core.
- [nerivalaitis](https://github.com/nerivalaitis) — the iOS 15 back-port, TrollStore
  packaging and the guest memory-allocation fallback that makes older devices work.
- [u/WorriedEquipment2241](https://www.reddit.com/user/WorriedEquipment2241/) for
  publicly demonstrating a separate touchHLE iOS experiment on a jailbroken device,
  which helped show the direction was worth pursuing.

Licensed under MPL-2.0, subject to the existing third-party licence requirements.
Upstream copyright headers and the licence are unchanged. touchHLE and HyperHLE are
the names of those projects and are used here only to identify them.
