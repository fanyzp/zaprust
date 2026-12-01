# Changelog

All notable changes to WhatsHeaven are recorded here. The format
follows Keep a Changelog, and the project uses semantic
versioning.

## [Unreleased]

### Changed

- The product is renamed from WhatsHaven to WhatsHeaven: the
  repository, the application name, and the technical identifiers
  (binary, data directory, keyring services) all carry the new
  name. WhatsHeaven starts from a fresh data directory and does
  not import WhatsHaven data; existing users re-link.

## [1.0.0] - 2026-12-01

The first release of WhatsHaven, a modern WhatsApp client
crafted in Rust. It links to an existing WhatsApp account as a
companion device and renders no web content: every screen is
drawn by the app itself.

### Highlights

- Chats with real-time messaging, message search, pins,
  mute, archive, labels, unread filters, and per-chat drafts
  that survive restarts.
- One-to-one and group voice and video calls, including
  picture-in-picture, screen sharing, and call history.
- Media end to end: photos, video, documents, voice notes
  with waveform playback, stickers, link previews, and
  location messages.
- Communities, channels, status updates, and business
  catalogs.
- Multiple accounts with per-account proxy support and an
  optional app lock with privacy blur.
- Chat export to Markdown, and a built-in updater that
  verifies a signed checksum file before installing anything.
- A fully offline demo mode with a scripted fictional world,
  so the whole interface can be explored without an account.
- WhatsHaven's own dusk dark theme and a right-edge navigation
  rail.

### Install

- Linux: an RPM package, or the one-line install script,
  which downloads the release, verifies its checksum and
  signature, and installs, updates, or repairs in place.
- Windows: a per-user installer that needs no administrator
  rights and updates or repairs in place when run again.
