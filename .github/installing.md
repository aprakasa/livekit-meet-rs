## Installing

| System | File |
| --- | --- |
| Windows 10 and 11 | `livekit-meet-…-windows-x64.zip`, or `windows-arm64` for ARM processors |
| macOS | `livekit-meet-…-macos-arm64.zip` for Apple silicon, `macos-x64` for Intel |
| Ubuntu 24.04 and newer | `livekit-meet-…-linux-x64.deb`, or `linux-arm64` |
| Other Linux systems | `livekit-meet-…-linux-x64.tar.gz`, with glibc 2.39 or newer |

The packages are not signed with a paid certificate, so the system warns at the first start:

- Windows: choose **More info**, then **Run anyway**.
- macOS: open **System Settings → Privacy & Security** and choose **Open Anyway**.

`livekit-meet-server-…` is the token server, for those who host their own meetings. `SHA256SUMS`
has the checksums. `gh attestation verify <file> --repo aprakasa/livekit-meet-rs` proves that a
file was built by this repository.
