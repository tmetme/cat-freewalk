# <img src="assets/custom-cursor.png" width="32" height="32" alt=""> Custom Cursor (CC)

[简体中文](README.md) · [日本語](README.ja.md) · [English](README.en.md)

[Website](https://cc.neko-tail.wang/en.html) · [Workshop](https://cc.neko-tail.wang/workshop/?lang=en) · [Overview and demo](https://neko-tail.wang/projects/cat-cursor/) · [Demo source](pages/)

<p align="center"><img src="assets/shaoye.png" width="130" alt="Shaoye, the default Maine Coon, tilting his head"></p>

**Move your pointer and watch Shaoye give chase.** The default companion is a silver tabby Maine Coon. Nudge the pointer and he follows it with his eyes. Move it farther away and he trots after it, cutting corners to catch up.

CC draws a character on a transparent layer above your desktop. Your system pointer stays visible, and clicks, drags and scrolling reach the app underneath. You can install a skin someone shared or design a character with its own look, personality and reactions.

The [website](https://cc.neko-tail.wang/en.html) shows [Galleon, the cel-shaded earth dragon](examples/galleon-cel/). Run `cat-cursor --config examples/galleon-cel/config.toml` from the repository root to see her amble after the pointer, spin a floating island and gather the islands under her chin for a nap.

## Download and run

Visit [Git](https://git.neko-tail.wang/aria/cat-cursor/releases) or [GitHub Releases](https://github.com/enorsona/cat-cursor/releases). Choose the package for your system. Extract ZIP and tar.gz archives before launching CC.

| System | Package suffix | How to start |
| --- | --- | --- |
| macOS on Apple silicon | `macos-arm64.dmg` | Open the disk image, drag **Custom Cursor** to Applications, then double-click the app |
| macOS on Apple silicon | `macos-arm64.tar.gz` | Run `./cat-cursor` in Terminal |
| Windows x64 | `windows-x86_64.zip` | Double-click `cat-cursor.exe` |
| Linux x86_64 with Hyprland | `linux-x86_64.tar.gz` | Run `./cat-cursor` in a Hyprland session |

Look for the pixel cat in the menu bar. When switching from the standalone binary, quit it first. If you used startup at login, toggle it off and back on in the app to refresh the path. Both versions share your user settings and skins. App updates verify the signature and replace the entire bundle. You can also run `"/Applications/Custom Cursor.app/Contents/MacOS/cat-cursor"` in Terminal.

This guide covers the current source tree. Check the release notes for features in a particular build. The executable and configuration directory keep the name `cat-cursor`. Commands below assume it’s on your `PATH`. From the extracted folder, use `./cat-cursor` or `.\cat-cursor.exe` in PowerShell.

On Windows, double-clicking CC or starting it at sign-in opens no console. Only one companion runs per sign-in session. If you launch CC again, the existing companion keeps running. You can still install skins and check for updates from the command line.

For troubleshooting, quit CC from the tray, then run `.\cat-cursor.exe --debug` in PowerShell from the extracted folder. Detailed logging lasts for that run only.

## Play with Shaoye

Open CC from the menu bar or system tray. If you already have a skin selected, CC keeps it. Choose **Skin → Maine Coon (Shaoye)** to switch back. Use **Size** to scale him from 35% to 300%, or try **Preview → Meow (Silent)**.

| Input | Shaoye’s reaction |
| --- | --- |
| Left-click | Swats with his left paw |
| Right-click or Ctrl + left-click | Swats with his right paw |
| Press the wheel | Jumps and lands with both paws |
| Drag with the left button | Reaches out to grab the pointer, then resumes the chase when you let go |
| Scroll vertically or horizontally | Rolls in the direction of the scroll, unless you hold Ctrl |
| Shake the pointer | Short strokes make him spin with hearts. Wider, faster strokes send him tumbling. |

His pace changes with his mood and the distance to the pointer. Each skin sets a speed limit that also applies during a chase or drag. Stop moving and Shaoye tests the ground with one hind paw before slowly backing up to leave room for tooltips. Wait a little longer and he curls up for a nap. On Windows and macOS, he keeps his stride across adjacent displays, including those to the left of or above the primary display.

On Hyprland, clicks and scrolling require read access to the relevant evdev devices. If Shaoye follows the pointer but ignores clicks, check the permissions on your pointing device.

## Find and share skins

Anyone can browse and download skins in the [Workshop](https://cc.neko-tail.wang/workshop/?lang=en). The website, Workshop and app support English, Japanese and Simplified Chinese.

- **Install from the Workshop** by choosing **Workshop → Refresh Downloads**. Pick a skin marked ↓ and switch to it under **Skin**. CC can fetch updates from the original author for skins installed this way.
- **Import a file** under **Skin → Import and Export → Open Import Folder**. Copy the `.ccskin` file there and choose **Install Skins from Folder**. Workshop updates leave local skins with the same ID intact.
- **Rate or comment** on a skin’s page after signing in with your [Neko Tail account](https://user.neko-tail.wang/). You can give it 1–5 stars, change your rating and delete your own comments.
- **Publish a skin you made** via **Workshop → Sign in to Neko Tail**. Only approve a request you started, and check that the eight characters in CC match the code in your browser. Select your skin and choose **Publish Current Skin**. Only the account that first published that ID can update it. To share a file privately, choose **Export Current Skin** without signing in.

Network features require `curl`. If you used the private Workshop, sign in again. You can revoke desktop access on your [Workshop account page](https://cc.neko-tail.wang/workshop/account?lang=en).

## Make a character with AI

Give your AI the [character guide](CHARACTER.md) and a short description. The guide is in Chinese and asks the AI to reply in your language.

> Make a little clockwork sparrow. It hops when walking and flies to catch up when the pointer is far away. It pecks on a left-click, flaps twice in excitement on a double-click and tucks its head under a wing when I stop. Give me the source folder and an importable .ccskin file.

Use `skin.json` for size, anchor, previews and speeds for walking, brisk walking, running and backing up. For frame animation, pair `sprite.png` with `sprite.json`. For a cel-shaded 3D character that turns to face any direction, use `model.json`. Both support declarative `behavior` rules for events, moods, probabilities and action sequences.

Try validating and exporting the [Orbit example](examples/orbit) from the repository root. Exporting creates a local file and prints its path. Nothing is uploaded.

```sh
cat-cursor --validate-skin examples/orbit
cat-cursor --share-skin examples/orbit
```

## Settings

**Settings → Language** changes the interface immediately. Startup at login, automatic CC updates and automatic Workshop skin updates are separate options, all off by default. When enabled, update checks run at startup and every 24 hours. Restart CC to apply an app update.

In `[display]`, `fps_limit`, `idle_fps` and `sleep_fps` default to 60, 30 and 15. Previews, interactions and backsteps use the active rate. A fully hidden overlay runs at 10 fps. Set `dynamic_fps = false` for a fixed rate. Built-in cats use GPU acceleration where available. Set the environment variable `CAT_CURSOR_FORCE_CPU=1` to troubleshoot rendering.

In `[cat.follow]`, `speed` can lower a skin’s speed limit. Set it to 0 to use the skin’s own limit. Set `track_path = false` to aim straight at the current pointer position. Adjust `fatigue` for stamina, `keep_distance` for the desired gap in logical pixels and `give_way_scale` for the distance stepped aside. If you jump the pointer onto a character, it moves clear at its own pace.

CC uses the file specified by `--config` first, then checks for `config.toml` in the working directory, then looks in the user configuration directory. The user file is `~/.config/cat-cursor/config.toml` on macOS and Linux or `%APPDATA%\cat-cursor\config.toml` on Windows.

This example shows Shaoye at 85% size and follows your system language. To size installed skins individually, set each skin’s ID under `[skin_scales]`. After editing the file, choose **Settings → Reload Settings and Skins**. See the [sample configuration](config.example.toml) for more options.

```toml
[display]
language = "auto"

[skin]
active = "builtin:maine_coon"

[cat]
scale = 0.85
```

## Build and test

Get the source from [Git](https://git.neko-tail.wang/aria/cat-cursor) or [GitHub](https://github.com/enorsona/cat-cursor). Install a stable Rust toolchain with support for the 2024 edition and run these commands from the repository root. On Windows, launch `.\target\release\cat-cursor.exe`.

```sh
cargo test --workspace --locked
cargo build --release --locked
./target/release/cat-cursor
```

On Apple silicon, [scripts/macos/package.sh](scripts/macos/package.sh) creates a DMG in `dist/`. See [signing and update tests](scripts/macos/README.md).

[cat-core](crates/cat-core) handles pursuit and behavior, [cat-render](crates/cat-render) draws the character, and [cat-app](crates/cat-app) connects to the OS and Workshop. See the [Workshop guide](workshop/README.md) for server deployment and tests.

## License and credits

[MIT](LICENSE)

Thanks to **bitan_paul** for the creative inspiration behind CC. Watch the [original Cat Cursor demo](https://cat-cursor-xi.vercel.app/).

Thanks to **exlinoex** for investigating [Windows transparency](https://github.com/enorsona/cat-cursor/pull/3) and **saddit** for sharing [GPU experiments](https://github.com/enorsona/cat-cursor/pull/5) and a [macOS app bundle](https://github.com/enorsona/cat-cursor/issues/6).
