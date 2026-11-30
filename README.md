<p align="center">
  <img src="docs/assets/icon-white.png#gh-dark-mode-only" width="120" alt="ZapRust">
  <img src="docs/assets/icon.png#gh-light-mode-only" width="120" alt="ZapRust">
</p>

<h1 align="center">ZapRust</h1>

<p align="center">A WhatsApp Client built natively with Rust.</p>

![Chats](docs/assets/zaprust-chats.png)

## Features

- Chats, groups, communities, and channels
- Voice notes with playback speed and seek
- Voice and video calls, group calls, call links, and in-call reactions
- Polls, reactions, replies, forwards
- Quick replies
- Dark and light themes in WhatsApp's native palette, plus generated themes from a single seed color
- Desktop notifications
- Chat lock and app lock, a blocked contacts page, system tray residence, and keyboard shortcuts
- Arabic and Hebrew text with proper shaping and reading order

## Install

### Linux (RPM)

One line, using the install script. It downloads the latest
release, verifies its checksum, and installs, updates, or
repairs ZapRust in place:

```sh
curl -fsSL https://github.com/fanyzp/zaprust/releases/latest/download/install.sh | sh
```

Or download `zaprust-linux-x86_64.rpm` from
[Releases](https://github.com/fanyzp/zaprust/releases) and
install it yourself:

```sh
sudo dnf install ./zaprust-linux-x86_64.rpm
```

### Windows

Download `ZapRust-Setup.exe` from
[Releases](https://github.com/fanyzp/zaprust/releases) and
run it. It installs per user, no administrator rights
needed, and adds a Start menu shortcut. Run it again to
update or repair.

Run ZapRust, then link your phone with the QR code or a pairing code, the same way as WhatsApp Web.
