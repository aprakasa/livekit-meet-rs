# Security

## Reporting a vulnerability

Please use GitHub's [private form](https://github.com/aprakasa/livekit-meet-rs/security/advisories/new)
instead of an issue, so that the problem is not public before it is fixed. Name the version, the
operating system and the steps to repeat it. Leave out real tokens, API secrets and passphrases.

Only the newest version gets fixes.

## What counts

Meeting links, names, chat messages and media come from other people and are not trusted. Examples
of a vulnerability:

- a link, a message or a participant that makes the app run code, open files or leak data
- the LiveKit API secret leaving `meet-server`, or a token that allows more than joining its room
- a token or a passphrase that ends up in logs or on disk
- media of an encrypted meeting that can be read without the passphrase
