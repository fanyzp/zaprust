//! Regression tests for the bubble width clamp crash
//! (PR #116): sizing a bubble in a pane narrower than the
//! 84 px bubble floor panicked in f32::clamp, and the same
//! starved pane starved the voice waveform rect the
//! playhead paint clamps into.

use super::{
    message_bubble, voice_seek_fraction, voice_wave_rect, BubbleAction, BubbleLayout, MediaCtx,
};
use eframe::egui::Vec2;

/// Regression test for the shipped 1.0.0 crash report
/// (f32::clamp panicking with min = 84.0, max = 79.357506).
/// The bubble cap is BUBBLE_SHARE of the stream width past
/// the avatar column: at a 146.21875 px stream the cap is
/// (146.21875 - 36) * 0.72 = 79.3575, under the 84 px floor
/// the width clamp used to demand. Sizing any bubble in
/// such a pane must not panic; the bubble takes the cap.
#[test]
fn message_bubble_survives_a_pane_narrower_than_the_bubble_floor() {
    let ctx = eframe::egui::Context::default();
    crate::theme::install_fonts(&ctx);
    let chats = core::model::demo_chats();
    let chat =
        chats.iter().find(|c| c.kind == core::model::ChatKind::Group).expect("a demo group chat");
    let msg = core::model::Message::theirs(1, "Ana", "hello", "10:00");
    let mut out = ctx.run_ui(eframe::egui::RawInput::default(), |ui| {
        eframe::egui::CentralPanel::default().show(ui, |ui| {
            for width in [146.21875, 130.0, 115.0] {
                ui.allocate_ui_with_layout(
                    Vec2::new(width, 300.0),
                    eframe::egui::Layout::top_down(eframe::egui::Align::Min),
                    |ui| {
                        let media = MediaCtx {
                            photo: None,
                            own_photo: None,
                            photo_tile: crate::media::PhotoTile::Idle,
                            photo_thumb: None,
                            photo_aspect: None,
                            sticker_tile: crate::media::PhotoTile::Idle,
                            video_tile: crate::media::VideoTile::Neutral,
                            video_thumb: None,
                            video_aspect: None,
                            voice: None,
                            voice_fetch: None,
                            sender_photo: None,
                            sender_color: None,
                            quoted_color: None,
                            view_once_opened: false,
                            view_once_unavailable: false,
                            downloading: false,
                            video_gif: false,
                            location_thumb: None,
                            document_thumb: None,
                            preview_thumb: None,
                            view_once: false,
                            tags: Vec::new(),
                        };
                        let layout = BubbleLayout {
                            group_first: true,
                            avatar_column: true,
                            show_avatar: false,
                            event_guests: 0,
                            mention_spans: Vec::new(),
                        };
                        let _ = message_bubble(
                            ui,
                            &msg,
                            chat,
                            core::theme::Tokens::dark(),
                            media,
                            layout,
                        );
                    },
                );
            }
        });
    });
    out.textures_delta.clear();
}

fn embed_test_media() -> MediaCtx {
    MediaCtx {
        photo: None,
        own_photo: None,
        photo_tile: crate::media::PhotoTile::Idle,
        photo_thumb: None,
        photo_aspect: None,
        sticker_tile: crate::media::PhotoTile::Idle,
        video_tile: crate::media::VideoTile::Neutral,
        video_thumb: None,
        video_aspect: None,
        voice: None,
        voice_fetch: None,
        sender_photo: None,
        sender_color: None,
        quoted_color: None,
        view_once_opened: false,
        view_once_unavailable: false,
        downloading: false,
        video_gif: false,
        location_thumb: None,
        document_thumb: None,
        preview_thumb: None,
        view_once: false,
        tags: Vec::new(),
    }
}

fn painted_text_rect(out: &eframe::egui::FullOutput, needle: &str) -> Option<eframe::egui::Rect> {
    out.shapes.iter().find_map(|clipped| match &clipped.shape {
        eframe::egui::Shape::Text(shape) if shape.galley.job.text.contains(needle) => {
            Some(clipped.shape.visual_bounding_rect())
        }
        _ => None,
    })
}

/// A click on a text bubble's link embed card opens the
/// card's URL: the regression test for the card that
/// painted like a button and answered clicks with the
/// text-selection fallthrough. A click on the body text
/// itself must not open anything.
#[test]
fn a_click_on_the_link_embed_card_opens_its_url() {
    let ctx = eframe::egui::Context::default();
    crate::theme::install_fonts(&ctx);
    let chats = core::model::demo_chats();
    let chat = chats.iter().find(|c| c.kind == core::model::ChatKind::Dm).expect("a demo dm chat");
    let mut msg = core::model::Message::theirs(7, "Ana", "read the docs", "10:00");
    msg.link_preview = Some(core::model::LinkPreview {
        title: "Docs".to_owned(),
        description: "The full manual".to_owned(),
        url: "https://example.com/docs".to_owned(),
        image: core::model::PreviewImage::None,
    });
    let mut frame = 0u32;
    let mut draw = |events: Vec<eframe::egui::Event>| {
        frame += 1;
        let screen =
            eframe::egui::Rect::from_min_size(eframe::egui::Pos2::ZERO, Vec2::new(800.0, 600.0));
        let input = eframe::egui::RawInput {
            screen_rect: Some(screen),
            time: Some(f64::from(frame) * 0.05),
            events,
            ..Default::default()
        };
        let mut action = None;
        let mut out = ctx.run_ui(input, |ui| {
            eframe::egui::CentralPanel::default().show(ui, |ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(500.0, 300.0),
                    eframe::egui::Layout::top_down(eframe::egui::Align::Min),
                    |ui| {
                        action = message_bubble(
                            ui,
                            &msg,
                            chat,
                            core::theme::Tokens::dark(),
                            embed_test_media(),
                            BubbleLayout {
                                group_first: false,
                                avatar_column: false,
                                show_avatar: false,
                                event_guests: 0,
                                mention_spans: Vec::new(),
                            },
                        );
                    },
                );
            });
        });
        out.textures_delta.clear();
        (out, action)
    };
    let (out, _) = draw(Vec::new());
    let (out, _) = draw(Vec::new());
    let card = painted_text_rect(&out, "Docs").expect("the embed title paints");
    let body = painted_text_rect(&out, "read the docs").expect("the body text paints");
    let opened = click_at(&mut draw, card.center());
    assert!(
        matches!(opened, Some(BubbleAction::OpenExternal(ref url)) if url == "https://example.com/docs"),
        "the card click opens its URL, got {opened:?}"
    );
    let on_text = click_at(&mut draw, body.center());
    assert!(
        !matches!(on_text, Some(BubbleAction::OpenExternal(_))),
        "a click on the body text opens nothing, got {on_text:?}"
    );
}

/// A primary click at `pos` over three frames of the
/// caller's draw, returning the last frame's bubble action.
fn click_at<F>(draw: &mut F, pos: eframe::egui::Pos2) -> Option<BubbleAction>
where
    F: FnMut(Vec<eframe::egui::Event>) -> (eframe::egui::FullOutput, Option<BubbleAction>),
{
    draw(vec![eframe::egui::Event::PointerMoved(pos)]);
    let event = |pressed: bool| eframe::egui::Event::PointerButton {
        pos,
        button: eframe::egui::PointerButton::Primary,
        pressed,
        modifiers: eframe::egui::Modifiers::NONE,
    };
    draw(vec![event(true)]);
    let (_, action) = draw(vec![event(false)]);
    action
}

/// The same starved pane starves the voice waveform rect:
/// at the crash geometry the inner width is 79.357506 - 16
/// = 63.357506, below the strip's fixed reserves (the
/// session pill lane and the download lane), so the rect
/// has no width left (on the pre-split tree it inverted;
/// voice_wave_rect now collapses it to empty instead, and
/// the seek math refuses an empty rect the same way). This
/// pins the geometry the playhead paint relies on.
#[test]
fn voice_wave_rect_inverts_when_the_pane_starves_it() {
    for (session, download) in [(true, false), (false, true)] {
        let wave = voice_wave_rect(0.0, 0.0, 63.357506, session, download);
        assert!(wave.width() <= 0.0, "starved wave rect inverts: {wave:?}");
        assert_eq!(voice_seek_fraction(wave, 60.0), 0.0);
    }
    let healthy = voice_wave_rect(0.0, 0.0, 340.0, true, false);
    assert!(healthy.width() > 0.0);
    assert_eq!(voice_seek_fraction(healthy, healthy.left()), 0.0);
    assert_eq!(voice_seek_fraction(healthy, healthy.right()), 1.0);
}
