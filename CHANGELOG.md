# Changelog

All notable changes to ZapRust are recorded here. The format
follows Keep a Changelog, and the project uses semantic
versioning.

## [1.0.0] - 2026-11-30

The first stable release of ZapRust, a native WhatsApp
desktop client written in Rust. It links to an existing
WhatsApp account as a companion device and renders no web
content: every screen is drawn by the app itself.

### Highlights

- Chats with real-time messaging, message search, pins,
  mute, archive, labels, unread filters, and per-chat drafts
  that survive restarts.
- One-to-one and group voice and video calls, including
  picture-in-picture, screen sharing, and call history.
- Media end to end: photos, video, documents, voice notes
  with waveform playback, stickers and GIFs, link previews,
  and location messages.
- Communities, channels, status updates, and business
  catalogs.
- Multiple accounts with per-account proxy support and an
  optional app lock with privacy blur.
- Chat export to a self-contained HTML archive, and a
  built-in updater that verifies a signed checksum file
  before installing anything.
- A fully offline demo mode with a scripted fictional world,
  so the whole interface can be explored without an account.

### Stability

This release closes a long hardening program: months of
systematic review over the full codebase, hundreds of
defects found and fixed, each pinned by a regression test,
with the complete test suite, linter, and formatter green
on the release tree.

### Install

- Linux: an RPM package, or the one-line install script,
  which downloads the release, verifies its checksum, and
  installs, updates, or repairs in place.
- Windows: a per-user installer that needs no administrator
  rights and updates or repairs in place when run again.
