use super::calls_favorites::favorite_chats;
use super::{
    call_back_icon, call_log_source, day_time_line, format_duration_label, group_calls,
    missed_date_label, picker_call_actions, relative_day,
};
use crate::state::{App, Args};
use core::model::{CallDirection, CallEntry, CallKind};

fn entry(
    id: u64,
    chat_id: u64,
    direction: CallDirection,
    missed: bool,
    timestamp: i64,
) -> CallEntry {
    CallEntry { id, chat_id, kind: CallKind::Voice, direction, missed, duration_secs: 0, timestamp }
}

#[test]
fn durations_read_like_the_reference() {
    assert_eq!(format_duration_label(131), "2 min 11 s");
    assert_eq!(format_duration_label(45), "45 s");
    assert_eq!(format_duration_label(367), "6 min 7 s");
    assert_eq!(format_duration_label(120), "2 min");
    assert_eq!(format_duration_label(3900), "1 h 5 min");
    assert_eq!(format_duration_label(0), "0 s");
}

#[test]
fn epoch_day_was_a_thursday() {
    // 1970-01-01: the day formatter gives its full date, so
    // the row shows the weekday, and that day was a Thursday.
    assert_eq!(relative_day(0), "Thursday");
}

#[test]
fn relative_days_name_today_yesterday_and_weekdays() {
    // The relative days are decided by the day distance,
    // not by matching the day formatter's words: today and
    // yesterday get their labels, older days their weekday.
    let now = crate::state::now_unix() as i64;
    let today = relative_day(now);
    let yesterday = relative_day(now - 86_400);
    let epoch = relative_day(0);
    assert_eq!(today, "Today");
    assert_eq!(yesterday, "Yesterday");
    assert_eq!(epoch, "Thursday", "older days fall back to the weekday name");
}

#[test]
fn day_time_line_reads_like_the_reference_log() {
    // The epoch was a Thursday at 00:00 UTC: a connected
    // call appends its talk time, a missed call never does.
    let mut connected = entry(1, 4, CallDirection::Incoming, false, 0);
    connected.duration_secs = 131;
    assert_eq!(day_time_line(&connected), "Thursday, 00:00 · 2 min 11 s");
    let missed = entry(2, 4, CallDirection::Incoming, true, 0);
    assert_eq!(day_time_line(&missed), "Thursday, 00:00");
    // A connected call without a recorded duration shows
    // no suffix either.
    let unrecorded = entry(3, 4, CallDirection::Outgoing, false, 3_600);
    assert_eq!(day_time_line(&unrecorded), "Thursday, 01:00");
}

/// The Calls surfaces render exactly one source
/// per mode: the persisted live history in live mode, the
/// scripted demo log in demo mode, never a mixture.
#[test]
fn call_log_source_never_mixes_live_and_demo() {
    let live = vec![entry(101, 4, CallDirection::Incoming, true, 300)];
    let demo = vec![entry(1, 4, CallDirection::Incoming, false, 300)];
    let chosen = call_log_source(true, &live, &demo);
    assert_eq!(chosen.len(), 1);
    assert_eq!(chosen[0].id, 101, "live mode renders the live history");
    let chosen = call_log_source(false, &live, &demo);
    assert_eq!(chosen.len(), 1);
    assert_eq!(chosen[0].id, 1, "demo mode renders the demo log");
}

/// The Missed filter runs over the persisted live entries
/// the same way it runs over the demo log: filtering keeps
/// only the missed rows.
#[test]
fn missed_filter_runs_over_live_entries() {
    let ctx = eframe::egui::Context::default();
    crate::theme::install_fonts(&ctx);
    let mut app = App::new(Args::parse(), &ctx);
    // App::new may have attempted a real live start against
    // this machine's data dir; the test owns the state from
    // here.
    app.session.live = None;
    app.session.live_mode = true;
    app.calls.live_entries = vec![
        entry(11, 4, CallDirection::Incoming, true, 300),
        entry(12, 2, CallDirection::Outgoing, false, 200),
        entry(13, 4, CallDirection::Incoming, false, 100),
    ];
    app.calls.missed_only = true;
    let source =
        call_log_source(app.session.live_mode, &app.calls.live_entries, &app.calls.entries);
    let rows = app.visible_call_rows(source);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].entry.id, 11, "only the missed entry survives the filter");
    assert!(rows[0].entry.missed);
}

#[test]
fn consecutive_same_chat_entries_group_with_a_count() {
    let entries = [
        entry(1, 4, CallDirection::Incoming, false, 300),
        entry(2, 4, CallDirection::Incoming, false, 200),
        entry(3, 4, CallDirection::Outgoing, false, 150),
        entry(4, 7, CallDirection::Incoming, true, 100),
        entry(5, 4, CallDirection::Incoming, false, 50),
    ];
    let refs: Vec<&CallEntry> = entries.iter().collect();
    let rows = group_calls(&refs);
    // The first pair groups (newest entry kept, count 2);
    // the outgoing entry breaks the run, and the later
    // incoming entry for chat 4 starts a new row because
    // another chat intervened.
    assert_eq!(rows.len(), 4);
    assert_eq!((rows[0].entry.id, rows[0].count), (1, 2));
    assert_eq!((rows[1].entry.id, rows[1].count), (3, 1));
    assert_eq!((rows[2].entry.id, rows[2].count), (4, 1));
    assert_eq!((rows[3].entry.id, rows[3].count), (5, 1));
}

/// Batch 6: the row's trailing call-back action carries the
/// entry's own kind, so calling back a video entry starts a
/// video call and a voice entry a voice call.
#[test]
fn call_back_icon_matches_the_entry_kind() {
    let mut video = entry(1, 4, CallDirection::Incoming, false, 0);
    video.kind = CallKind::Video;
    assert_eq!(call_back_icon(&video), crate::icons::Icon::Video);
    let voice = entry(2, 4, CallDirection::Outgoing, false, 0);
    assert_eq!(call_back_icon(&voice), crate::icons::Icon::Phone);
}

/// A picker row carries both call actions, voice and
/// video, each with its own glyph and locale label, in
/// demo and live rows alike: video calling is built, so
/// both modes offer both kinds. Windows is the one
/// exception: it has no camera capture, so the video
/// action is not offered there at all.
#[test]
fn picker_rows_carry_voice_and_video_actions() {
    for live_mode in [false, true] {
        let actions = picker_call_actions(live_mode);
        assert!(!actions[0].video);
        assert_eq!(actions[0].icon, crate::icons::Icon::Phone);
        assert_eq!(actions[0].label_key, "calls.voice");
        if cfg!(target_os = "windows") {
            assert_eq!(actions.len(), 1);
        } else {
            assert_eq!(actions.len(), 2);
            assert!(actions[1].video);
            assert_eq!(actions[1].icon, crate::icons::Icon::Video);
            assert_eq!(actions[1].label_key, "calls.video");
        }
    }
}

/// Batch 6: the unified row has no per-row info button left
/// in either layout: the info dock is reached from the
/// opened chat's header instead. This reads the module's
/// own source because the button was a hand-painted click
/// zone, not a widget a frame test can query.
#[test]
fn no_per_row_info_button_remains() {
    let source = include_str!("calls.rs");
    // The searched spellings are assembled in pieces so
    // this test's own text cannot satisfy them.
    let zone = concat!("call", "_info");
    let glyph = concat!("Icon::", "Info");
    assert!(!source.contains(zone), "the info click zone is gone");
    assert!(!source.contains(glyph), "the info glyph is gone");
}

/// An app in live mode over a hand-fed fake session: the
/// command receiver stands in for the fake backend, so a
/// call the UI starts is observed as the exact backend
/// command it sends.
fn fake_call_app(
    ctx: &eframe::egui::Context,
) -> (App, std::sync::mpsc::Receiver<backend::BackendCommand>) {
    crate::theme::install_fonts(ctx);
    let mut app = App::new(Args::parse(), ctx);
    let (cmd_tx, cmd_rx) = std::sync::mpsc::channel::<backend::BackendCommand>();
    let (_evt_tx, evt_rx) = std::sync::mpsc::channel::<backend::BackendEvent>();
    let mut jids = std::collections::HashMap::new();
    jids.insert(4, "6281234567890@s.whatsapp.net".to_owned());
    app.session.live = Some(crate::live::LiveSession {
        saved_contacts: std::collections::HashMap::new(),
        saved_contact_forms: std::collections::HashMap::new(),
        retired_contact_forms: std::collections::HashMap::new(),
        saved_contacts_report_step: 0,
        orphaned_contact_forms: std::collections::HashSet::new(),
        sync_finishing: false,
        chat_positions: std::collections::HashMap::new(),
        roster_generation: 0,
        archive_starred_generation: 0,
        pending_archive: None,
        channels: backend::BackendChannels { commands: cmd_tx, events: evt_rx },
        status: crate::live::LinkStatus::Linked,
        qr: None,
        qr_expires_at: None,
        pair_code: None,
        pair_code_at: None,
        passkey: None,
        passkey_ceremony: Default::default(),
        account: "Test account".to_owned(),
        meta_ai_jid: None,
        connected_at: None,
        syncing: false,
        sync_last_activity: None,
        synced_once: false,
        sync_percent: None,
        sync_completed_at: None,
        seeded_unread: std::collections::HashSet::new(),
        msg_index: std::collections::HashMap::new(),
        msg_index_complete: std::collections::HashSet::new(),
        ephemeral_index: std::collections::BTreeMap::new(),
        store: None,
        jids,
        messages: std::collections::HashMap::new(),
        times: std::collections::HashMap::new(),
        fake: true,
        logout_requested: false,
        app_state_resyncing: false,
        flags: std::collections::HashMap::new(),
        engaged_chats: std::collections::HashSet::new(),
        photo_refs: std::collections::HashMap::new(),
        voice_refs: std::collections::HashMap::new(),
        video_refs: std::collections::HashMap::new(),
        video_thumbs: std::collections::HashMap::new(),
        poster_refs: std::collections::HashMap::new(),
        video_dims: std::collections::HashMap::new(),
        document_refs: std::collections::HashMap::new(),
        gif_videos: std::collections::HashSet::new(),
        sticker_anim: std::collections::HashMap::new(),
        sticker_thumbs: std::collections::HashMap::new(),
        document_thumbs: std::collections::HashMap::new(),
        location_thumbs: std::collections::HashMap::new(),
        preview_thumbs: std::collections::HashMap::new(),
        view_once_ids: std::collections::HashSet::new(),
        verified_names: std::collections::HashMap::new(),
        verified_levels: std::collections::HashMap::new(),
        verified_checked: std::collections::HashSet::new(),
        sticker_refs: std::collections::HashMap::new(),
        photo_thumbs: std::collections::HashMap::new(),
        message_mentions: std::collections::HashMap::new(),
        names: std::collections::HashMap::new(),
        avatar_bytes: std::collections::HashMap::new(),
        media_thumb_budget: crate::live::ByteBudget::default(),
        avatar_byte_budget: crate::live::ByteBudget::default(),
        avatar_missing: std::collections::HashMap::new(),
        avatar_requested: std::collections::HashSet::new(),
        history: std::collections::HashMap::new(),
        channel_meta: std::collections::HashMap::new(),
        channel_infos: std::collections::HashMap::new(),
        server_ids: std::collections::HashMap::new(),
        channel_history: std::collections::HashMap::new(),
        pending_channel_votes: std::collections::HashMap::new(),
        channels_list_requested: false,
        channel_info_requested: std::collections::HashSet::new(),
        history_armed: std::collections::HashSet::new(),
        paged_chats: std::collections::HashSet::new(),
        paged_to_start: std::collections::HashSet::new(),
        history_boundary: std::collections::HashSet::new(),
        poll_ballots: std::collections::HashMap::new(),
        event_ballots: std::collections::HashMap::new(),
    });
    app.session.live_mode = true;
    app.chatlist.chats = core::model::demo_chats();
    (app, cmd_rx)
}

/// A video entry's call-back opens the chat but
/// starts nothing: video calling is not built, so the
/// action answers with the honest error notice and no
/// StartCall reaches the backend (a simulated video call
/// in the fake overstated the live gap). A voice entry's
/// call-back still starts its call through the same path.
#[test]
fn call_back_starts_the_entry_kind_through_the_fake_session() {
    let ctx = eframe::egui::Context::default();
    let (mut app, cmd_rx) = fake_call_app(&ctx);
    // Opening a chat warms its send cache, so the
    // StartCall is preceded by that warm command; drain to
    // the call command, skipping warms.
    let next_start_call = || loop {
        match cmd_rx.try_recv() {
            Ok(backend::BackendCommand::WarmChatCache { .. }) => continue,
            Ok(backend::BackendCommand::StartCall { chat_jid, video }) => {
                break (chat_jid, video);
            }
            other => panic!("expected one StartCall command, got {other:?}"),
        }
    };
    app.call_chat(4, CallKind::Video);
    assert_eq!(app.chatlist.selected_chat, 4, "the call-back opens the entry's chat");
    let (chat_jid, video) = next_start_call();
    assert_eq!(chat_jid, "6281234567890@s.whatsapp.net");
    assert!(video, "a video entry calls back as a video call");
    app.call_chat(4, CallKind::Voice);
    let (chat_jid, video) = next_start_call();
    assert_eq!(chat_jid, "6281234567890@s.whatsapp.net");
    assert!(!video, "a voice entry calls back as a voice call");
}

/// Batch 6: in demo mode a call-back opens the chat and
/// nothing else: the demo has no call path, so no call is
/// faked and no notice claims one.
#[test]
fn call_back_in_demo_opens_the_chat_without_a_call() {
    let ctx = eframe::egui::Context::default();
    crate::theme::install_fonts(&ctx);
    let mut app = App::new(Args::parse(), &ctx);
    app.session.live = None;
    app.session.live_mode = false;
    app.chatlist.chats = core::model::demo_chats();
    app.chatlist.selected_chat = 2;
    app.shell.notice = None;
    app.call_chat(4, CallKind::Voice);
    assert_eq!(app.chatlist.selected_chat, 4);
    assert!(app.calls.active.is_none(), "no call is simulated in demo mode");
    assert!(app.shell.notice.is_none(), "no notice claims a call happened");
}

/// Whether any painted shape in the frame is a mesh
/// textured with `tex` (the way a profile photo paints:
/// a textured disc fan, see `paint_photo_avatar`).
fn frame_carries_texture(
    shapes: &[eframe::egui::epaint::ClippedShape],
    tex: eframe::egui::TextureId,
) -> bool {
    shapes.iter().any(|clipped| match &clipped.shape {
        eframe::egui::Shape::Mesh(mesh) => mesh.texture_id == tex,
        _ => false,
    })
}

/// Drives the desktop Calls panel for a few frames and
/// returns the last frame's shapes.
fn drive_calls_panel(
    app: &mut App,
    ctx: &eframe::egui::Context,
) -> Vec<eframe::egui::epaint::ClippedShape> {
    let mut time = 0.0f64;
    let mut shapes = Vec::new();
    for _ in 0..3 {
        time += 0.05;
        let input = eframe::egui::RawInput {
            screen_rect: Some(eframe::egui::Rect::from_min_size(
                eframe::egui::Pos2::ZERO,
                eframe::egui::Vec2::new(1180.0, 760.0),
            )),
            time: Some(time),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ctx| {
            let mut root = eframe::egui::Ui::new(
                ctx.clone(),
                eframe::egui::Id::unique("calls_avatar_test_root"),
                eframe::egui::UiBuilder::new().max_rect(eframe::egui::Rect::from_min_size(
                    eframe::egui::Pos2::ZERO,
                    eframe::egui::Vec2::new(1180.0, 760.0),
                )),
            );
            app.draw_calls_panel(&mut root);
        });
        out.textures_delta.clear();
        shapes = out.shapes;
    }
    shapes
}

/// A small valid PNG: the staged picture's bytes.
fn staged_png() -> Vec<u8> {
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        2,
        2,
        image::Rgba([200, 30, 30, 255]),
    ))
    .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
    .unwrap();
    png
}

/// The defect this fix closes: in a real live session the
/// Calls panel took its photos from the demo map, which is
/// empty there by construction, so a caller whose real
/// picture the avatar pipeline already held still painted
/// as an initials disc. The funnel resolves the staged
/// picture (asserted first, so the photo is known to
/// exist); the painted panel frame must carry it.
#[test]
fn calls_panel_paints_the_callers_live_photo() {
    let ctx = eframe::egui::Context::default();
    let (mut app, _cmd_rx) = fake_call_app(&ctx);
    // A real live session, not the fake backend's test
    // mode: demo fixtures may not stand in as content.
    app.session.live.as_mut().unwrap().fake = false;
    app.shell.portrait = false;
    app.session
        .live
        .as_mut()
        .unwrap()
        .put_avatar_bytes("6281234567890@s.whatsapp.net".to_owned(), staged_png());
    app.calls.live_entries = vec![entry(11, 4, CallDirection::Incoming, false, 300)];
    let chat = app.chatlist.chats.iter().find(|c| c.id == 4).unwrap().clone();
    let photo = app
        .chat_avatar_photo(&ctx, &chat)
        .expect("the funnel resolves the caller's staged picture");
    let shapes = drive_calls_panel(&mut app, &ctx);
    assert!(
        frame_carries_texture(&shapes, photo),
        "the panel paints the caller's live photo, not the initials disc"
    );
}

/// The demo regression guard: in demo mode the panel
/// paints the bundled portraits exactly as before (the
/// caller's bundled portrait texture is in the frame).
#[test]
fn calls_panel_demo_frame_keeps_the_bundled_portraits() {
    let ctx = eframe::egui::Context::default();
    crate::theme::install_fonts(&ctx);
    let mut app = App::new(Args::parse(), &ctx);
    app.session.live = None;
    app.session.live_mode = false;
    app.shell.portrait = false;
    app.chatlist.chats = core::model::demo_chats();
    app.calls.entries = super::demo_call_log(1_700_000_000);
    let photo =
        app.demo_avatar(&ctx, "Mike Johnson").expect("the demo fixture resolves in demo mode");
    let shapes = drive_calls_panel(&mut app, &ctx);
    assert!(
        frame_carries_texture(&shapes, photo),
        "the demo panel still paints the bundled portrait"
    );
}

/// The resolver the panel paints from: a DM caller and a
/// group with staged pictures resolve through the funnel;
/// a chat with no JID in the session and a chat whose JID
/// has no picture anywhere stay absent from the map, so
/// their rows keep the painted fallback.
#[test]
fn call_photos_resolves_only_chats_with_a_picture() {
    let ctx = eframe::egui::Context::default();
    let (mut app, _cmd_rx) = fake_call_app(&ctx);
    app.session.live.as_mut().unwrap().fake = false;
    {
        let session = app.session.live.as_mut().unwrap();
        session.put_avatar_bytes("6281234567890@s.whatsapp.net".to_owned(), staged_png());
        // The Lake House group (chat 1) gets a JID and a
        // picture of its own; chat 7 gets a JID but no
        // picture anywhere.
        session.jids.insert(1, "120207035588901@g.us".to_owned());
        session.put_avatar_bytes("120207035588901@g.us".to_owned(), staged_png());
        session.jids.insert(7, "6281234567891@s.whatsapp.net".to_owned());
    }
    let photos = app.call_photos(&ctx, &[4, 1, 7, 2, 999]);
    assert!(photos.contains_key(&4), "the DM caller's picture resolves");
    assert!(photos.contains_key(&1), "the group's own picture resolves");
    assert!(!photos.contains_key(&7), "a JID with no picture stays absent");
    assert!(!photos.contains_key(&2), "a chat with no JID in the session stays absent");
    assert!(!photos.contains_key(&999), "an unknown chat id stays absent");
}

/// Demo identity at the map level: over the demo log's
/// chats, the funnel map agrees with the demo map wherever
/// the demo map resolves, and resolves nothing the demo
/// map does not, so demo frames cannot change.
#[test]
fn call_photos_in_demo_mode_matches_the_demo_map() {
    let ctx = eframe::egui::Context::default();
    crate::theme::install_fonts(&ctx);
    let mut app = App::new(Args::parse(), &ctx);
    app.session.live = None;
    app.session.live_mode = false;
    app.chatlist.chats = core::model::demo_chats();
    let ids: Vec<u64> = super::demo_call_log(1_700_000_000).iter().map(|e| e.chat_id).collect();
    let via_funnel = app.call_photos(&ctx, &ids);
    let via_demo = app.demo_photos(&ctx);
    let mut checked = 0;
    for id in ids {
        match via_demo.get(&id) {
            Some(tex) => {
                assert_eq!(via_funnel.get(&id), Some(tex), "chat {id} keeps its portrait");
                checked += 1;
            }
            None => assert!(!via_funnel.contains_key(&id), "chat {id} gains no picture"),
        }
    }
    assert!(checked > 0, "the demo log names chats with portraits");
}

#[test]
fn favorites_section_reads_the_roster_favorite_flag() {
    let chats = core::model::demo_chats();
    let favorites = favorite_chats(&chats, "");
    assert!(!favorites.is_empty(), "the demo roster carries a favorite");
    assert!(favorites
        .iter()
        .all(|c| c.favorite && !c.locked && c.kind != core::model::ChatKind::Channel));
    assert!(favorites.iter().any(|c| c.id == 1), "the pinned demo group is a favorite");
}

#[test]
fn favorites_section_honors_search_lock_and_channel_rules() {
    let mut chats = core::model::demo_chats();
    for chat in &mut chats {
        chat.favorite = false;
    }
    chats[0].favorite = true;
    let locked_id = chats[1].id;
    chats[1].favorite = true;
    chats[1].locked = true;
    let found = favorite_chats(&chats, "dexter");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].title, "Dexter Morgan");
    assert!(favorite_chats(&chats, "").iter().all(|c| c.id != locked_id));
    assert!(favorite_chats(&chats, "nobody").is_empty());
}

#[test]
fn missed_date_label_uses_the_native_day_month_year_form() {
    assert_eq!(missed_date_label(0), "01/01/1970");
}

/// The Favorites section's See all pill is wired, not
/// decorative: a pointer click on the pill (located from
/// the frame's own painted text, not a guessed coordinate)
/// switches the panel to the full favorites list.
#[test]
fn see_all_pill_opens_the_full_favorites_list() {
    let ctx = eframe::egui::Context::default();
    crate::theme::install_fonts(&ctx);
    let mut app = App::new(Args::parse(), &ctx);
    app.session.live = None;
    app.session.live_mode = false;
    app.shell.portrait = false;
    app.chatlist.chats = core::model::demo_chats();
    app.calls.entries = super::demo_call_log(crate::state::now_unix() as i64);
    let shapes = drive_calls_panel(&mut app, &ctx);
    let center = shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            eframe::egui::Shape::Text(text) if text.galley.job.text == "See all" => Some(text.pos),
            _ => None,
        })
        .expect("the favorites section paints its See all pill");
    let click = |app: &mut App, events: Vec<eframe::egui::Event>| {
        let input = eframe::egui::RawInput {
            screen_rect: Some(eframe::egui::Rect::from_min_size(
                eframe::egui::Pos2::ZERO,
                eframe::egui::Vec2::new(1180.0, 760.0),
            )),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ctx| {
            let mut root = eframe::egui::Ui::new(
                ctx.clone(),
                eframe::egui::Id::unique("calls_see_all_test_root"),
                eframe::egui::UiBuilder::new().max_rect(eframe::egui::Rect::from_min_size(
                    eframe::egui::Pos2::ZERO,
                    eframe::egui::Vec2::new(1180.0, 760.0),
                )),
            );
            app.draw_calls_panel(&mut root);
        });
        out.textures_delta.clear();
    };
    click(&mut app, vec![eframe::egui::Event::PointerMoved(center)]);
    click(
        &mut app,
        vec![eframe::egui::Event::PointerButton {
            pos: center,
            button: eframe::egui::PointerButton::Primary,
            pressed: true,
            modifiers: eframe::egui::Modifiers::default(),
        }],
    );
    click(
        &mut app,
        vec![eframe::egui::Event::PointerButton {
            pos: center,
            button: eframe::egui::PointerButton::Primary,
            pressed: false,
            modifiers: eframe::egui::Modifiers::default(),
        }],
    );
    click(&mut app, vec![]);
    assert!(
        super::calls_favorites::favorites_all_open(&ctx),
        "the pill click switches the panel to the full favorites list"
    );
}

/// Drives the portrait Calls panel for a few frames and
/// returns the last frame's shapes, at the phone width the
/// portrait slice is built for.
fn drive_calls_panel_portrait(
    app: &mut App,
    ctx: &eframe::egui::Context,
) -> Vec<eframe::egui::epaint::ClippedShape> {
    let mut time = 0.0f64;
    let mut shapes = Vec::new();
    for _ in 0..3 {
        time += 0.05;
        let input = eframe::egui::RawInput {
            screen_rect: Some(eframe::egui::Rect::from_min_size(
                eframe::egui::Pos2::ZERO,
                eframe::egui::Vec2::new(450.0, 800.0),
            )),
            time: Some(time),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ctx| {
            let mut root = eframe::egui::Ui::new(
                ctx.clone(),
                eframe::egui::Id::unique("calls_portrait_test_root"),
                eframe::egui::UiBuilder::new().max_rect(eframe::egui::Rect::from_min_size(
                    eframe::egui::Pos2::ZERO,
                    eframe::egui::Vec2::new(450.0, 800.0),
                )),
            );
            app.draw_calls_panel(&mut root);
        });
        out.textures_delta.clear();
        shapes = out.shapes;
    }
    shapes
}

/// Whether any painted text in the frame reads `label`.
fn frame_carries_text(shapes: &[eframe::egui::epaint::ClippedShape], label: &str) -> bool {
    shapes.iter().any(|clipped| match &clipped.shape {
        eframe::egui::Shape::Text(text) => text.galley.job.text == label,
        _ => false,
    })
}

/// Whether any painted text in the frame starts with `prefix`:
/// the shared favorite row ellipsizes long names at phone
/// width, so the row is proven by its visible start.
fn frame_carries_text_prefix(shapes: &[eframe::egui::epaint::ClippedShape], prefix: &str) -> bool {
    shapes.iter().any(|clipped| match &clipped.shape {
        eframe::egui::Shape::Text(text) => text.galley.job.text.starts_with(prefix),
        _ => false,
    })
}

/// CodeRabbit PR #232: the portrait Favorites section sat
/// inside Recent's non-empty branch, so an empty call log
/// hid it entirely. The section is built from the roster,
/// never from the log, so it renders above the empty state.
#[test]
fn portrait_favorites_render_when_the_call_log_is_empty() {
    let ctx = eframe::egui::Context::default();
    crate::theme::install_fonts(&ctx);
    let mut app = App::new(Args::parse(), &ctx);
    app.session.live = None;
    app.session.live_mode = false;
    app.shell.portrait = true;
    app.chatlist.chats = core::model::demo_chats();
    app.calls.entries = Vec::new();
    let shapes = drive_calls_panel_portrait(&mut app, &ctx);
    assert!(
        frame_carries_text(&shapes, "Favorites"),
        "the section header paints over an empty log"
    );
    assert!(frame_carries_text(&shapes, "See all"), "the See all pill paints over an empty log");
    assert!(
        frame_carries_text_prefix(&shapes, "Lake House"),
        "the favorite row paints over an empty log"
    );
}

/// The same hole through search: a query that matches a
/// favorite but no log row hid the section behind the
/// "no match" empty state.
#[test]
fn portrait_favorites_render_when_search_matches_no_recent_row() {
    let ctx = eframe::egui::Context::default();
    crate::theme::install_fonts(&ctx);
    let mut app = App::new(Args::parse(), &ctx);
    app.session.live = None;
    app.session.live_mode = false;
    app.shell.portrait = true;
    app.chatlist.chats = core::model::demo_chats();
    app.calls.entries = vec![entry(11, 4, CallDirection::Incoming, false, 300)];
    app.calls.search = "lake".to_owned();
    let shapes = drive_calls_panel_portrait(&mut app, &ctx);
    assert!(
        frame_carries_text(&shapes, "Favorites"),
        "the section header paints when search matches no log row"
    );
    assert!(
        frame_carries_text(&shapes, "See all"),
        "the See all pill paints when search matches no log row"
    );
}

/// The Missed filter still hides the section: it filters
/// the call log, and the section is not part of the log.
#[test]
fn portrait_missed_filter_still_hides_the_favorites_section() {
    let ctx = eframe::egui::Context::default();
    crate::theme::install_fonts(&ctx);
    let mut app = App::new(Args::parse(), &ctx);
    app.session.live = None;
    app.session.live_mode = false;
    app.shell.portrait = true;
    app.chatlist.chats = core::model::demo_chats();
    app.calls.entries = Vec::new();
    app.calls.missed_only = true;
    let shapes = drive_calls_panel_portrait(&mut app, &ctx);
    assert!(!frame_carries_text(&shapes, "Favorites"), "the Missed filter hides the section");
}

/// The dial sheet's Call action runs the entered number
/// through the existing contact lookup: exactly one
/// LookupContact leaves, carrying the number as typed, and
/// the sheet tracks it as its in-flight check.
#[test]
fn dial_sheet_call_dispatches_the_number_lookup() {
    let ctx = eframe::egui::Context::default();
    let (mut app, cmd_rx) = fake_call_app(&ctx);
    app.calls.dial.open = true;
    app.calls.dial.number = "+62 812-3456-7890".to_owned();
    app.start_call_dial_lookup();
    assert_eq!(
        app.calls.dial.checking.as_deref(),
        Some("+62 812-3456-7890"),
        "the sheet tracks the lookup it started"
    );
    let sent: Vec<backend::BackendCommand> = cmd_rx.try_iter().collect();
    assert_eq!(sent.len(), 1, "exactly one command leaves");
    match &sent[0] {
        backend::BackendCommand::LookupContact { phone } => {
            assert_eq!(phone, "+62 812-3456-7890");
        }
        other => panic!("expected the LookupContact, got {other:?}"),
    }
}

/// A number too short to be one never reaches the lookup:
/// no command leaves and no check is tracked.
#[test]
fn dial_sheet_call_ignores_a_short_number() {
    let ctx = eframe::egui::Context::default();
    let (mut app, cmd_rx) = fake_call_app(&ctx);
    app.calls.dial.open = true;
    app.calls.dial.number = "123".to_owned();
    app.start_call_dial_lookup();
    assert!(app.calls.dial.checking.is_none(), "no check is tracked");
    assert!(cmd_rx.try_iter().next().is_none(), "no command leaves");
}

/// The dial sheet's resolved lookup closes the sheet and
/// starts a voice call against the resolved chat, through
/// the same start path a picker choice takes.
#[test]
fn dial_resolution_starts_a_voice_call_to_the_resolved_chat() {
    let ctx = eframe::egui::Context::default();
    let (mut app, cmd_rx) = fake_call_app(&ctx);
    app.calls.dial.open = true;
    app.calls.dial.number = "6281234567890".to_owned();
    app.calls.dial.checking = Some("6281234567890".to_owned());
    let chat = backend::LiveChat {
        jid: "6281234567890@s.whatsapp.net".to_owned(),
        title: "Dialed Contact".to_owned(),
        kind: backend::LiveChatKind::Dm,
        preview: String::new(),
        preview_sender: None,
        timestamp: 0,
        unread: 0,
        unread_reported: false,
        archived: false,
        locked: false,
        pinned: false,
        ephemeral_secs: 0,
        muted: false,
        mute_until: 0,
        parent_jid: None,
        is_parent: false,
        from_history: false,
    };
    app.apply_call_dial_resolved(chat, None);
    assert!(!app.calls.dial.open, "the sheet closes on resolution");
    assert!(app.calls.dial.checking.is_none(), "the check is released");
    assert_eq!(
        app.chatlist.selected_chat,
        crate::live::jid_id("6281234567890@s.whatsapp.net"),
        "the resolved chat opens"
    );
    let sent: Vec<backend::BackendCommand> = cmd_rx.try_iter().collect();
    assert!(
        sent.iter().any(|cmd| matches!(
            cmd,
            backend::BackendCommand::StartCall { chat_jid, video }
                if chat_jid == "6281234567890@s.whatsapp.net" && !video
        )),
        "a voice StartCall leaves for the resolved JID, got {sent:?}"
    );
}
