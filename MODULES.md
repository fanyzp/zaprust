# MODULES.md: module map, ownership, and boundary rules

This document is the ownership contract for the WhatsHeaven codebase.
One feature = one module = one owner. A change names its owning
module; a module's files are the only files its owner edits, plus
the small shared registries listed below, by appending at the
marked points only.

The boundaries are enforced mechanically by
`scripts/check-modules.sh` (see "Fences" below) and by CI: the
`fences` job in `.github/workflows/ci.yml` runs the same script.
Rules here are not conventions: if a rule has a fence, the fence
failing means the change does not land.

The modularization program (steps 0 to 10) is complete. This
document stands as the official ownership record for the
codebase structure it produced.

## Layers and dependency direction

Imports flow downward only. A module may use `core`, `ui-kit`,
`backend::contract`, and the shared `Effect` type. A feature module
never imports another feature module.

| Layer | Crate / area | May depend on |
|---|---|---|
| 0 | `crates/core` (model, theme tokens + generator, filter, crash, update) | nothing in the workspace |
| 1 | `crates/store` (schema, messages, chats, search, media, settings_kv) | `core` |
| 2 | `crates/backend` contract (`contract/`) | `core` |
| 2 | `crates/backend` whatsapp + fake implementations | contract, `core`, the vendored library |
| 3 | `crates/ui-kit` (widgets, icons, doodle, emoji font, anim, motion, theme helpers) | `core`, egui, plus the support crates listed in `scripts/module-fences.conf` |
| 4 | `crates/app` feature modules (below) | all of the above, via contract |
| 5 | `crates/features/*` (export-chat, stickers) | `core` |

`ui-kit` is pure drawing: functions take a painter/ui, the theme
tokens, and plain view data, and return an optional action. It never
sees `App`, session state, or the backend.

## App feature modules (layer 4)

| Module | Owns (surface) | State partition | Gate command |
|---|---|---|---|
| `shell/` | rail, titlebar, layout (fixed list width, mobile mode), destination router, effect execution | `ShellState` | `cargo test -p app shell::` |
| `chatlist/` | list header, filter chips, rows, archived row | `ChatListState` | `cargo test -p app chat_list::` |
| `conversation/` | message stream, `bubble/` (text, media, poll, voice, system, measure, click, head, paint_media, paint_cards, paint_interactive, tail), composer | `ConversationState` | `cargo test -p app conversation::` |
| `panels/status.rs` | Status panel (module `updates`) | `PanelState` | `cargo test -p app updates::` |
| `panels/channels.rs` | Channels panel (module `channels`) | `PanelState` | `cargo test -p app channels::` |
| `panels/communities.rs` | Communities panel (module `community`) | `PanelState` | `cargo test -p app community::` |
| `panels/calls.rs` | Calls panel (module `calls`) | `PanelState` (view), `CallState` (live call) | `cargo test -p app calls::` |
| `panels/starred.rs` | Starred panel (module `starred`) | `PanelState` | `cargo test -p app starred::` |
| `panels/gallery.rs` | Media gallery overlay | `PanelState`, `MediaState` | `cargo test -p app panels::` |
| `settings/` | `mod.rs` is the registry, `shell.rs` the panel shell, one file per settings section | `SettingsState` | `cargo test -p app settings::` |
| `profile/` | profile panel, contact dock, disappearing messages, business card | `PanelState` | `cargo test -p app profile::` |
| `live/` | session lifecycle, event handlers per domain in `live/events/`, actions, message model | `SessionState` | `cargo test -p app live::` |
| `connect.rs`, `lock_ui.rs`, `crash_ui.rs`, `tray/`, `update.rs` | entry flows and platform glue, one owner each | `SessionState`, `ShellState` | `cargo test -p app` |

The split steps through step 9 have landed: `chatlist/` and
`shell/` (step 6, without `chatlist/archived.rs`: archived is a
filter mode of the one list, drawn by the same row loop; and
without `shell/effects.rs`: the Effect queue was deferred at
step 2, so there is no enum to move yet), `settings/shell.rs`
(step 7), and the destination panels under `panels/` (step 7:
status, channels, communities, calls, starred; the panel files
keep their pre-split module names via #[path] attributes in
main.rs, so call sites and test paths are unchanged). The
backend (step 8) and store (step 9) layouts are in their own
sections below.

## Backend modules (layer 2, step 8)

Step 8 split the three backend monoliths along the contract and
per-domain seams; `lib.rs` re-exports the full public API, so
the app crate is unchanged.

| Area | Layout | Owns |
|---|---|---|
| `contract/` | `mod.rs`, `commands.rs`, `events.rs`, `types.rs` | the `BackendCommand` / `BackendEvent` contract and the `Live*` types the app consumes |
| `downloads.rs` | one file at the crate root | downloaded-media file naming, eviction, and per-chat/per-message removal |
| `whatsapp/session/` | `mod.rs` (setup, event wiring, the dispatch loop), `dispatch.rs` (router + core commands), `dispatch_messages.rs`, `dispatch_media.rs`, `dispatch_calls.rs`, `dispatch_status.rs`, `tests.rs` | the live session driver; command arms live in the per-domain `try_handle_*` handlers, which return the command unclaimed when it is not theirs |
| `whatsapp/` domain modules | `privacy.rs`, `status_privacy.rs`, `groups.rs`, `community.rs`, `channels.rs`, `business.rs`, `profile.rs`, `heal_titles.rs`, `send_queue.rs`, `reupload.rs`, `contact_ops.rs`, `history_page.rs`, `session_helpers.rs` | the session command handlers and helpers for one domain each, called from the session router |
| `whatsapp/translate/` | `mod.rs`, `messages.rs`, `profile.rs`, `groups.rs`, `calls.rs`, `tests/` | protocol-to-contract translation per payload domain |
| `fake/` | `mod.rs` (the `FakeBackend` run loop and router), `messages.rs`, `chats.rs`, `channels.rs`, `calls.rs`, `groups.rs`, `group_permissions.rs`, `community.rs`, `business.rs`, `profile.rs`, `contacts.rs`, `status.rs`, `poll_quiz.rs`, `env.rs`, `png.rs`, `tests.rs` | the scripted fake backend, one fixture/handler file per domain |

The session and fake run loops share one shape: a thin driver
owns the loop state (a `SessionCtx` / `FakeCtx`), and each
domain handler takes the context plus the command and either
handles it or hands it back unclaimed.

Split plans for successor files still over 1,500 lines (rule
6): `contract/events.rs` (2,144) and `contract/types.rs`
(1,747) are flat enum/type catalogs; if they grow past their
ceilings they split per domain (chats, calls, business) along
the `commands.rs` grouping. `fake/messages.rs` (2,901) splits
per fixture family (scripted chats, stress, easter eggs) if it
grows. `whatsapp/translate/messages.rs` (2,311) splits the
history-sync payload path from the live-message path if it
grows. `whatsapp/util.rs` (2,909) and `whatsapp/calls.rs`
(1,768) predate step 8 and are owned by step 9's remainder
pass.

## Store modules (layer 1, step 9)

Step 9 split the store monolith per entity; `lib.rs` keeps the
crate root (the error type, the encryption entry points, the
shared message payload type, the flag constants, the `Store`
struct and its counters, and the crate's test module, which is
most of the file's remaining lines) and re-exports the public
API, so callers are unchanged.

| File | Owns |
|---|---|
| `schema.rs` | schema version, the migration ladder, the open path, and the one-time maintenance passes (freelist purge, view-once caption scrub, deleted-space reclaim) |
| `messages.rs` | the message write path (the single owner of the drain path) and message reads: upserts, row decoding, deletes, flag and ref updates, tallies, delivery and reaction writes, starred reads |
| `chats.rs` | chat rows and renames, favorites, labels, quick replies, the call history, and the JSON export |
| `search.rs` | the global message search and its `SearchHit` type |
| `media.rs` | profile picture rows and the sticker references derived from archived messages |
| `settings_kv.rs` | the `store_meta` key-value settings: blocked chats, sticker favorites, recent-sticker removal cutoffs |

Six helper methods are `pub(crate)` because a sibling module
(or the crate-root test module) calls them across the new file
boundaries: `Store::init`, `Store::scrub_view_once_captions_once`,
`Store::reclaim_deleted` and `Store::checkpoint_truncate`
(schema), `Store::parse_message_data` (messages), and
`Store::set_meta_raw` (settings_kv). No public signature
changed. Split plan for the one successor file over 1,500
lines (rule 6): `messages.rs` (1,574) splits the read path
(messages, newest, before, reporting, starred) from the write
path if it grows past its ceiling.

## Interface rules

1. A feature module mutates only its own domain state partition.
   Reading another domain's state goes through a query method the
   owning domain exposes; writing another domain's fields is
   forbidden.
2. Cross-domain effects travel as typed `Effect` values returned to
   the shell, which executes them. Feature code never calls another
   feature module's functions directly. (The `Effect` enum arrives
   at modularization step 2; from that step the fence checks that
   feature modules do not import each other.)
3. No new `impl App` blocks. Feature logic is free functions or
   `impl` on the domain state struct:
   `fn draw(state: &mut ChatListState, svc: &Services, t: &Tokens, ui) -> Vec<Effect>`.
4. `ui-kit` knows nothing about `App`, `Services`, or the backend.
5. Locale strings are per domain: `crates/app/locales/<domain>.toml`
   (from step 1). Adding a key edits the domain's own file only.
   Translations mirror the same split one level down
   (`crates/app/locales/id/<domain>.toml`); the fence counts the
   seven top-level source files, and the i18n tests hold the
   translations to the same key ownership.
6. New `.rs` files over 1,000 lines (production) or 2,500 lines
   (dedicated test files) cannot land; see the fences. A file over
   1,500 lines must carry a split plan in this document.

## Fences (scripts/check-modules.sh)

Where the fences run: locally with `scripts/check-modules.sh`,
and in CI by the `fences` job in `.github/workflows/ci.yml`.
That workflow is manual-dispatch only (owner rule for this
repository), so the fences run on every manual dispatch. The
`--ratchet <base-ref>` comparison is a local / pre-push gate run
against the change's own base; a manual dispatch has no
per-change base ref, so CI runs the plain fence pass, which
enforces every ceiling in the manifest directly. Exit code 1
with named violations when any fence fails.

| Fence | Rule | Number |
|---|---|---|
| File length | production `.rs` ceiling | 1,000 lines |
| File length | dedicated test file ceiling | 2,500 lines |
| Function length | new function ceiling (brace count; clippy is the backstop) | 100 lines |
| Function length | clippy `too_many_lines`, denied via workspace lints | threshold in `clippy.toml` |
| Function complexity | clippy `cognitive_complexity`, denied via workspace lints | threshold in `clippy.toml` |
| `impl App` | allowed only in the frozen legacy manifest set | shrink-only |
| Root `App` fields | allowed only in the frozen baseline field list; new state goes to the owning domain partition | shrink-only |
| Domain state fields | the field set of each partitioned domain struct (`SessionState`, `Services`, and the step 3b/3c structs as they land) is frozen in the manifest (`statefield` entries); a new field needs the same review as a new root field | shrink-only, active from step 3a |
| Oversize legacy files/functions | per-entry ceilings in `scripts/module-fences-manifest.txt` | shrink-only |
| Dependency direction | ui-kit code (widgets, icons, doodle, emoji_font, anim, motion, theme) must not reference state, live, shell, or feature modules; since step 4 the code lives in `crates/ui-kit`, so the crate boundary enforces this and its dependencies are restricted to the allowlist in `scripts/module-fences.conf` | allowlist, active from step 4 |
| Locale domains | `crates/app/locales/` holds exactly the seven domain files (`common`, `shell`, `chatlist`, `conversation`, `calls`, `panels`, `settings`); every key's first segment belongs to its file's domain (mapping in `scripts/check_modules.py`); no key defined twice | active from step 1 |

RATCHET RULE (owner directive): every number above, every
threshold in `clippy.toml`, and every ceiling in the manifest may
only ever decrease. `scripts/check-modules.sh --ratchet <base-ref>`
verifies this against a base commit; it runs locally and
pre-push, against the change's own base (CI runs the plain fence
pass, per "Where the fences run" above). Loosening any limit
requires the repository owner's explicit approval.

Tightening schedule: each modularization split step lowered the
clippy thresholds to the new measured maximum of the tree and
removed or lowered the manifest entries for the files it split.
The entries that remain at program end are the standing legacy
ceilings; successor files over 1,500 lines carry split plans in
the module sections above.

Split successors: when a step splits a manifest file, the file's
entries are replaced by entries for the successor files at their
measured sizes (the moved code keeps its per-function ceilings;
the split itself is not growth). A successor swap may add entries
and will flag under `--ratchet` against the pre-split base; the
step record carries the mapping. No successor entry may exceed
the size of the code that moved into it, and every successor
entry only shrinks from there.

## Legacy debt at step 0 (measured on the nui base)

- 43 production/test files over their ceiling, the largest
  `crates/app/src/live/events.rs` at 26,491 lines (split: step 2),
  `crates/app/src/state.rs` at 5,952 (step 3), `crates/app/src/bubble.rs`
  at 4,764 (step 5), `crates/backend/src/lib.rs` at 6,853,
  `crates/backend/src/whatsapp/translate.rs` at 7,272, and
  `crates/backend/src/fake.rs` at 9,228 (step 8),
  `crates/store/src/lib.rs` at 6,856 (step 9).
- 56 files contain `impl App` blocks (frozen set in the manifest;
  the count includes the path-qualified `impl crate::state::App`
  form used across `live/` and `motion.rs`, which a plain text
  search undercounts).
- The root `App` struct carries 238 fields (frozen set in the
  manifest; partitioned at step 3). Step 3a landed: `state.rs`
  became `state/mod.rs` (5,676 lines) plus `state/session.rs`
  and `state/services.rs`; the root struct now carries 175
  fields, 58 of them moved to `SessionState` and 7 to
  `Services`. The full field mapping is in
  `docs/STATE-FIELDS.md`. Steps 3b and 3c partition the rest.
  One documented scaffolding cost: `App::new` measures 664
  lines against its 660 ceiling (the two nested constructor
  literals add four header/closer lines); its manifest entry
  moved to the `state/mod.rs` path at the measured size.
  Step 3b landed: `state/chatlist.rs`, `state/conversation.rs`,
  and `state/panels.rs` hold 13 + 56 + 47 more fields; the root
  struct is down to 62 fields. Step 3c completed the partition:
  `state/settings.rs` (26 fields), `state/shell.rs` (28),
  `state/calls.rs` (the `CallState`, renamed from `CallsState`),
  and `state/media.rs` (`MediaState`, which also absorbed the
  root `recorder` field). The root `App` struct now holds
  exactly the nine domain fields: session, services, chatlist,
  conversation, calls, panels, settings, media, shell.
  Measurement rule (learned at 3b): access-path lengthening
  makes rustfmt reflow lines, so a step's manifest entries are
  re-measured on the final formatted tree, never before the
  formatting pass; entries corrected this way are reflow
  corrections, not code growth, and the step record lists them.
- Functions over 100 lines: 131 by the fence's brace-count measure,
  the largest `draw_profile_dock` at about 1,809 lines (frozen
  per-function ceilings in the manifest; split with their owning
  steps).
- Two legacy ui-kit seed dependency references (manifest `uidep`
  entries): `widgets/buttons.rs` test code and `motion.rs` read
  `crate::state`; both were removed at step 4, when the seed code
  moved into `crates/ui-kit` (the `impl App` block stayed in the
  app's motion facade; the buttons test pins the rail width with
  a local constant). The `uidep` manifest section is now empty.
- Step 4 allowlist note (the dependency-direction change the
  fence config requires a note for): `UIKIT_ALLOWED_DEPS` gained
  `unicode-segmentation` (UAX #29 grapheme boundaries for the
  ellipsize helpers in `widgets/indicators.rs`) and `image`
  (bundled-icon decoding in `widgets/brand.rs`). Both are pure
  support libraries; ui-kit still knows nothing about App,
  state, or the backend.
- Phase 1 CodeRabbit fix wave allowlist note (the same
  dependency-direction change): `UIKIT_ALLOWED_DEPS` gained
  `skrifa`, so `emoji_font.rs` can parse a candidate system
  emoji font with the parser egui's own rasterizer uses and
  skip a corrupt file instead of registering it unchecked.
  skrifa is a pure font-parsing library already in the tree
  as egui's dependency; ui-kit still knows nothing about App,
  state, or the backend.
- Phase 1 CodeRabbit fix wave successor swaps (the same
  pattern as step 4's media_hub split; no ceiling was
  raised): the status panel state (`UpdatesState` and its
  entry/viewer types, plus the decode-negative cache that
  sat beside it) moved from `state/mod.rs` to
  `state/panels.rs`, and `upsert_status` moved from
  `panels/status.rs` to join it; `live/session.rs` shed
  `live/session/archive_load.rs` (the archive snapshot
  read and the apply-slice arithmetic) and
  `live/session/teardown.rs` (the status mirror clear);
  `live/events/messages.rs` shed
  `live/events/messages/reaction_write.rs` (reaction
  store-write coalescing); `live/events/mod.rs` shed
  `live/events/chat_merge.rs` (the upsert mute merge) and
  `live/events/intake.rs` (the capped channel intake and
  the logged chat-row flush); two proof tests moved out
  of the legacy test files into
  `live/events/reaction_batch_tests.rs` and
  `live/events/own_profile_proof_tests.rs`, and the voice
  waveform tests moved from `conversation/bubble/mod.rs`
  to `conversation/bubble/voice.rs`, the geometry's home.
  The `shell/viewer.rs` manifest file entry was removed:
  the file is back under the default ceiling, so the
  legacy entry went stale.
