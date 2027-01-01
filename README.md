# LiveKit Meet, in Rust

A native desktop version of [LiveKit Meet](https://github.com/livekit-examples/meet), built with
[GPUI](https://crates.io/crates/gpui) and the [LiveKit Rust SDK](https://github.com/livekit/rust-sdks).

This is an unofficial client. It is not made or endorsed by LiveKit.

![A meeting of four with the chat open, half in the dark and half in the light look](.github/assets/screenshot.webp)

## Features

- Video meetings with chat, screen and window sharing, and optional end-to-end encryption
- Background effects: blur or a picture, computed on your own machine
- Settings with a camera preview and a choice of camera, microphone and speaker
- Meeting links to share, which others paste into the app
- Light and dark look, or the same as the system
- Any LiveKit server: the public demo, self-hosted or LiveKit Cloud

Shortcuts in a meeting: <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>A</kbd> toggles the microphone and
<kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>V</kbd> the camera. On macOS, use <kbd>Cmd</kbd>.

It is tested on Windows 11. Automated tests also pass on Linux and macOS, but there the camera and
the sound have not been tried by hand yet.

## Install

Download the package for your system from the
[releases](https://github.com/aprakasa/livekit-meet-rs/releases/latest): Windows 10 and 11, macOS, and
Linux, each for x64 and ARM. The notes of each release say which file to take and how to get past the
warning about the missing certificate.

## Use

Start a meeting, or paste the code or link of one. The app uses
[meet.livekit.io](https://meet.livekit.io), so others can also join from a browser. That is LiveKit's
public demo: it sees the name and the meeting code you enter, and nobody guarantees that it stays
available.

For meetings on your own server, there are two ways:

- **Change**, on the first screen, takes the address of any other
  [LiveKit Meet](https://github.com/livekit-examples/meet) that you or your company hosts.
- **Custom server** joins any LiveKit server by its URL and a token, without LiveKit Meet.

Recording works if the LiveKit Meet server has it set up, and not in encrypted meetings.

## Build

You need [rustup](https://rustup.rs), which installs the right version of Rust by itself. The first
build downloads WebRTC and takes several minutes.

- **Windows**: the MSVC build tools of Visual Studio 2022 17.14 or later. Then `cargo run`.
- **Linux**: on Ubuntu 24.04, `.github/install-linux-deps.sh` installs what is missing. Then
  `cargo run`.
- **macOS**: `crates/meet-app/macos/bundle.sh` builds `target/LiveKit Meet.app`. Only as a bundle may
  the app use the camera and the microphone.

To try it alone, start the app twice and pick "Test pattern" as the camera in one of them.
`MEET_API_URL` sets the LiveKit Meet server for one start, for example `http://localhost:3000`.

## Differences from the web app

- Noise suppression is WebRTC's own and always on. The web app's "enhanced" noise cancellation is
  Krisp, which is proprietary.

## Workspace

| Crate         | Role                                                                       |
| ------------- | -------------------------------------------------------------------------- |
| `meet-core`   | Meeting links, room ids and wire types. Pure logic.                        |
| `meet-rtc`    | The meeting itself: connection, media, background effects, chat. No UI.    |
| `meet-ui`     | GPUI theme, video view, participant tile and grid.                         |
| `meet-app`    | The desktop app, `livekit-meet`.                                           |

`meet-app` → `meet-ui` → `meet-rtc`, and `meet-app` → `meet-core`.

## Contribute

Conventions for code and commits, and the checks to run before each commit, are in
[AGENTS.md](AGENTS.md). The tests of whole meetings need a local LiveKit server:

```sh
docker run --rm --detach -p 7880:7880 -p 7881:7881 -p 7882:7882/udp livekit/livekit-server --dev --bind 0.0.0.0 --node-ip 127.0.0.1
cargo test --workspace --test meeting -- --ignored
```

## License

[Apache-2.0](LICENSE)

## Credits

The sources and licenses of the segmentation model and the background pictures are in
[SOURCES.md](crates/meet-rtc/assets/SOURCES.md).

The guests in the screenshot come from Blender's open movies:
[Sintel](https://durian.blender.org) and [Big Buck Bunny](https://peach.blender.org), © Blender
Foundation, [CC BY 3.0](https://creativecommons.org/licenses/by/3.0/), and
[Spring](https://studio.blender.org/films/spring/), © Blender Foundation,
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The pictures are cropped.
