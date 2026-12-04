<p align="center">
  <img src="docs/assets/icon-white.png#gh-dark-mode-only" width="120" alt="WhatsHeaven">
  <img src="docs/assets/icon.png#gh-light-mode-only" width="120" alt="WhatsHeaven">
</p>

<h1 align="center">WhatsHeaven</h1>

<p align="center">A modern WhatsApp client, crafted in Rust.</p>

![Chats](docs/assets/whatsheaven-chats.png)

## Features

- Chats, groups, communities, and channels
- Voice notes with playback speed and seek
- Voice and video calls, group calls, call links, and in-call reactions
- Polls, reactions, replies, forwards
- Quick replies
- Dark and light themes in WhatsHeaven's own dusk palette, plus generated themes from a single seed color
- Desktop notifications
- Deep links: whatsheaven://chat/<jid> opens a conversation, whatsheaven://join/<code> opens the join dialog
- Chat lock and app lock, a blocked contacts page, system tray residence, start at login, and keyboard shortcuts
- Arabic and Hebrew text with proper shaping and reading order

## Install

### Linux (RPM)

One line, using the install script. It downloads the latest
release, verifies its checksum and signature, and installs,
updates, or repairs WhatsHeaven in place:

```sh
curl -fsSL https://github.com/t3z4/whatsheaven/releases/latest/download/install.sh | sh
```

Or download `whatsheaven-linux-x86_64.rpm` from
[Releases](https://github.com/t3z4/whatsheaven/releases) and
install it yourself:

```sh
sudo dnf install ./whatsheaven-linux-x86_64.rpm
```

### Linux (Debian and Ubuntu)

Download the `.deb` for the release, for example
`whatsheaven_1.0.0_amd64.deb`, from
[Releases](https://github.com/t3z4/whatsheaven/releases) and
install it yourself:

```sh
sudo apt install ./whatsheaven_1.0.0_amd64.deb
```

### Windows

Download `WhatsHeaven-Setup.exe` from
[Releases](https://github.com/t3z4/whatsheaven/releases) and
run it. It installs per user, no administrator rights
needed, and adds a Start menu shortcut. Run it again to
update or repair.

Run WhatsHeaven, then link your phone with the QR code or a pairing code, the same way as WhatsApp Web.

## Built with

- [egui and eframe](https://github.com/emilk/egui), the immediate-mode UI toolkit every screen is drawn with
- [whatsapp-rust](https://github.com/oxidezap/whatsapp-rust), the WhatsApp protocol library the backend speaks through
- [rusqlite](https://github.com/rusqlite/rusqlite) with SQLCipher, the encrypted local archive for chats and messages
- [tokio](https://tokio.rs), the async runtime under the backend's network work
- [keyring](https://github.com/open-source-cooperative/keyring-rs), OS credential storage for saved keys
- [image](https://github.com/image-rs/image), photo, video poster and sticker decoding
- [ureq](https://github.com/algesten/ureq), the small HTTPS client behind update checks and downloads

## Disclaimer

WhatsHeaven is an unofficial client. It is not affiliated with, endorsed by, or sponsored by WhatsApp LLC or Meta Platforms, Inc. "WhatsApp" is a trademark of its respective owner.
