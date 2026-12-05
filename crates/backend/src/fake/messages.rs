//! Fake message fixtures and command handlers.

use std::time::Duration;

use crate::{BackendCommand, BackendEvent, EventSink, LiveChatKind, LiveMessage, OwnProfile};

use super::*;

/// A deterministic fixture picture (a valid PNG) for the
/// demo world's avatar and sticker fetches: a light disc on a
/// two-tone field, hue derived from the seed so different
/// identities get visibly different pictures. Demo and test
/// fixtures only; the real backend serves real bytes.
/// One second of silence as a real Ogg/Opus stream (the same
/// encoding WhatsApp voice notes use), served by the demo
/// script's voice fetches so the playback path can be
/// rehearsed end to end in demo. Generated once with
/// ffmpeg's libopus from a silent source; it decodes with the
/// app's own player (its decode-of-silence test pins the
/// format contract).
pub(super) const FIXTURE_VOICE_OPUS: &[u8] = &[
    0x4f, 0x67, 0x67, 0x53, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x72, 0x91,
    0xd9, 0x3b, 0x00, 0x00, 0x00, 0x00, 0xed, 0xe8, 0xbc, 0x6b, 0x01, 0x13, 0x4f, 0x70, 0x75, 0x73,
    0x48, 0x65, 0x61, 0x64, 0x01, 0x01, 0x38, 0x01, 0x80, 0xbb, 0x00, 0x00, 0x00, 0x00, 0x00, 0x4f,
    0x67, 0x67, 0x53, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x72, 0x91, 0xd9,
    0x3b, 0x01, 0x00, 0x00, 0x00, 0x1f, 0xb7, 0x9b, 0xa4, 0x01, 0x3e, 0x4f, 0x70, 0x75, 0x73, 0x54,
    0x61, 0x67, 0x73, 0x0d, 0x00, 0x00, 0x00, 0x4c, 0x61, 0x76, 0x66, 0x36, 0x32, 0x2e, 0x31, 0x32,
    0x2e, 0x31, 0x30, 0x32, 0x01, 0x00, 0x00, 0x00, 0x1d, 0x00, 0x00, 0x00, 0x65, 0x6e, 0x63, 0x6f,
    0x64, 0x65, 0x72, 0x3d, 0x4c, 0x61, 0x76, 0x63, 0x36, 0x32, 0x2e, 0x32, 0x38, 0x2e, 0x31, 0x30,
    0x32, 0x20, 0x6c, 0x69, 0x62, 0x6f, 0x70, 0x75, 0x73, 0x4f, 0x67, 0x67, 0x53, 0x00, 0x00, 0x80,
    0xbb, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x72, 0x91, 0xd9, 0x3b, 0x02, 0x00, 0x00, 0x00, 0x30,
    0x38, 0x80, 0xb8, 0x32, 0x0f, 0x11, 0x12, 0x12, 0x12, 0x12, 0x12, 0x12, 0x12, 0x12, 0x12, 0x12,
    0x12, 0x12, 0x12, 0x12, 0x12, 0x12, 0x12, 0x12, 0x12, 0x12, 0x12, 0x12, 0x12, 0x12, 0x12, 0x12,
    0x12, 0x12, 0x12, 0x12, 0x12, 0x12, 0x12, 0x12, 0x12, 0x12, 0x12, 0x12, 0x12, 0x12, 0x12, 0x12,
    0x12, 0x12, 0x12, 0x12, 0x12, 0x12, 0x78, 0x0b, 0xe4, 0xc1, 0x36, 0xec, 0xc5, 0x8d, 0x8c, 0x49,
    0x46, 0x99, 0x9d, 0xac, 0x00, 0x78, 0x07, 0xc9, 0x72, 0x27, 0xe1, 0x44, 0xea, 0x55, 0xf1, 0xf0,
    0xc0, 0xd5, 0xde, 0x97, 0x8c, 0x90, 0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12,
    0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0,
    0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9,
    0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79,
    0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07,
    0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20,
    0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d,
    0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67,
    0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa,
    0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12,
    0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0,
    0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9,
    0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79,
    0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07,
    0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20,
    0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d,
    0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67,
    0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa,
    0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12,
    0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0,
    0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9,
    0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79,
    0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07,
    0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20,
    0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d,
    0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67,
    0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa,
    0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12,
    0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0,
    0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9,
    0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79,
    0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07,
    0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20,
    0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d,
    0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67,
    0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa,
    0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12,
    0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0,
    0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9,
    0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79,
    0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07,
    0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20,
    0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d,
    0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67,
    0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa,
    0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12,
    0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0,
    0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9,
    0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79,
    0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07,
    0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20,
    0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67, 0xf3, 0x1d,
    0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67,
    0xf3, 0x1d, 0xc1, 0x20, 0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa,
    0xef, 0x67, 0xf3, 0x1d, 0xc1, 0x20, 0x4f, 0x67, 0x67, 0x53, 0x00, 0x04, 0xb8, 0xbc, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x72, 0x91, 0xd9, 0x3b, 0x03, 0x00, 0x00, 0x00, 0xa9, 0x7a, 0x61, 0x25,
    0x01, 0x12, 0x78, 0x07, 0xc9, 0x79, 0xc8, 0xc9, 0x57, 0xc0, 0xa2, 0x12, 0x23, 0xfa, 0xef, 0x67,
    0xf3, 0x1d, 0xc1, 0x20,
];

/// A real 1-second H.264 MP4 (128x96, 10 fps), generated with
/// ffmpeg's testsrc: the same generated fixture the app crate's
/// player tests demux, copied so the fake can serve video bytes
/// and downloads that actually decode and play.
pub(super) const FIXTURE_MP4: &[u8] = include_bytes!("../testdata/tiny.mp4");

/// The scripted messages for the DM chat, including one poll, one
/// link message with a scripted preview, and one message that a
/// later scripted revoke targets.
#[must_use]
/// The marathon fixture: 600 deterministic messages over
/// ten days, alternating sides, with varied lengths, one poll
/// and one event, so the windowed stream path (and its day
/// dividers) can be exercised end to end. Message bodies carry
/// their ordinal, so a screenshot can be checked against the
/// fixture: message N says "Marathon message N".
pub fn scripted_marathon_messages() -> Vec<LiveMessage> {
    let base = 1_699_000_000_i64;
    let mut out = Vec::new();
    for i in 1..=600_i64 {
        let from_me = i % 2 == 0;
        let body = match i % 10 {
            0 => format!(
                "Marathon message {i}. This is one of the long ones: it wraps over several lines so the stream measures a tall bubble, with a second sentence to fill the width and a third for good measure."
            ),
            5 => format!("Marathon message {i}.\nA second line follows the first."),
            _ => format!("Marathon message {i}"),
        };
        let mut msg = LiveMessage::text(
            format!("marathon-{i}"),
            FAKE_MARATHON_JID,
            if from_me { None } else { Some("Marathon Partner".to_owned()) },
            body,
            base + (i - 1) * 1_500,
            from_me,
        );
        if !from_me {
            msg.sender_jid = Some(FAKE_MARATHON_JID.to_owned());
        }
        if i == 300 {
            msg.kind = crate::LiveMessageKind::Poll {
                question: "Marathon checkpoint: keep going?".to_owned(),
                options: vec![("Yes".to_owned(), 4), ("Almost there".to_owned(), 2)],
                multiple: false,
                my_votes: vec![0],
                correct: None,
            };
            msg.poll_secret = Some(vec![3u8; 32]);
            msg.poll_creator = Some(FAKE_MARATHON_JID.to_owned());
        }
        if i == 450 {
            msg.kind = crate::LiveMessageKind::Event {
                name: "Marathon finish line party".to_owned(),
                description: "At the park gate".to_owned(),
                start_time: base + 700_000,
                end_time: base + 710_800,
                location: "City park".to_owned(),
                join_link: String::new(),
                scheduled_call: false,
                extra_guests: true,
                canceled: false,
                my_rsvp: Some(crate::EventRsvp::Going),
                going: 3,
                maybe: 1,
                not_going: 0,
            };
            msg.event_secret = Some(vec![5u8; 32]);
            msg.event_creator = Some(FAKE_MARATHON_JID.to_owned());
            msg.event_ballots = vec![
                (FAKE_MARATHON_JID.to_owned(), crate::EventRsvp::Going),
                ("10000000007@s.whatsapp.net".to_owned(), crate::EventRsvp::Going),
                ("10000000008@s.whatsapp.net".to_owned(), crate::EventRsvp::Maybe),
            ];
        }
        out.push(msg);
    }
    out
}

/// The scripted DM conversation the fake serves on link.
/// The scripted Meta AI conversation (Meta AI fixture gate
/// only): my prompt and the assistant's physics summary, whose
/// formulas ride in the same `$...$` / `$$...$$` math segments
/// the real bot's answers carry, so the app's math rendering
/// runs against representative content.
pub fn scripted_meta_ai_messages() -> Vec<LiveMessage> {
    let prompt = LiveMessage::text(
        "fake-meta-prompt-1",
        FAKE_META_AI_JID,
        None,
        "Ringkasin fisika kelas 12 buat ujian besok, yang rumus-rumusnya aja",
        1_796_007_900,
        true,
    );
    let reply = LiveMessage::text(
        "fake-meta-reply-1",
        FAKE_META_AI_JID,
        Some("Meta AI".to_owned()),
        "*Ringkasan Fisika*\n\
         \n\
         *3. Fluida Statis*\n\
         \u{2022} $P = P_0 + \\rho g h$, $P = F/A$\n\
         \u{2022} Pascal: $F_1/A_1 = F_2/A_2$\n\
         \u{2022} Archimedes: $F_A = \\rho g V_{celup}$, berat semu $= W - F_A$\n\
         \n\
         *4. Fluida Dinamis*\n\
         \u{2022} Kontinuitas: $Av$ tetap, $Q = Av$\n\
         \u{2022} Bernoulli: $P + \\frac{1}{2}\\rho v^2 + \\rho g h$ tetap\n\
         \u{2022} Torricelli: $v = \\sqrt{2gh}$\n\
         \n\
         *5. Getaran / GHS*\n\
         \u{2022} $x = A \\sin \\omega t$, $v = A\\omega \\cos \\omega t$, $a = -\\omega^2 x$\n\
         \u{2022} Pegas: $T = 2\\pi\\sqrt{m/k}$, Bandul: $T = 2\\pi\\sqrt{L/g}$\n\
         \n\
         $$E = \\frac{1}{2} k A^2$$\n\
         \n\
         Mau aku bikinin juga versi hafalan 1 halaman / flashcard?",
        1_796_007_960,
        false,
    );
    vec![prompt, reply]
}

pub fn scripted_messages() -> Vec<LiveMessage> {
    // The poll sits after the three-photo album run: the archive
    // returns messages in timestamp order, so the scripted vector
    // must agree with that order for the round-trip test.
    let mut poll = LiveMessage::text(
        "fake-poll-1",
        FAKE_DM_JID,
        Some("Sarah Miller".to_owned()),
        "",
        1_700_000_253,
        false,
    );
    poll.kind = crate::LiveMessageKind::Poll {
        question: "Where should we have lunch today?".to_owned(),
        options: vec![
            ("The deli on 5th".to_owned(), 3),
            ("Sushi place".to_owned(), 5),
            ("Delivery".to_owned(), 1),
        ],
        multiple: false,
        my_votes: Vec::new(),
        correct: None,
    };
    // The scripted poll carries a (placeholder) creation secret
    // and its creator, like a real creation message does, so the
    // app archives them and re-registers the secret next session.
    // The fake does no poll crypto; the bytes are a stand-in.
    poll.poll_secret = Some(vec![0xFA; 32]);
    poll.poll_creator = Some(FAKE_DM_JID.to_owned());
    let mut link = LiveMessage::text(
        "fake-link-1",
        FAKE_DM_JID,
        Some("Sarah Miller".to_owned()),
        "Read this: https://example.com/city-guide, the guide is complete.",
        1_700_000_275,
        false,
    );
    link.link_preview = Some(crate::LivePreview {
        title: "City Guide 2026 (sample)".to_owned(),
        description: "Scripted link preview from test mode, not a real fetch result.".to_owned(),
        url: "https://example.com/city-guide".to_owned(),
        thumbnail: None,
    });
    link.reactions = vec![("👍".to_owned(), 1)];
    // Sarah's event: she is going (her ballot is scripted with
    // it, so the card's tally and the archived ballots agree),
    // I have not answered yet. The creation secret is a
    // placeholder like the poll's: the fake does no event
    // crypto, the bytes are a stand-in the app archives and
    // re-registers next session.
    let mut event = LiveMessage::text(
        "fake-event-1",
        FAKE_DM_JID,
        Some("Sarah Miller".to_owned()),
        "",
        1_700_000_280,
        false,
    );
    event.kind = crate::LiveMessageKind::Event {
        name: "Rooftop dinner".to_owned(),
        description: "Bringing the city guide notes; booking is under my name.".to_owned(),
        start_time: 1_700_086_400,
        end_time: 1_700_097_200,
        location: "Skyline Rooftop, Harbor Avenue".to_owned(),
        join_link: String::new(),
        scheduled_call: false,
        extra_guests: true,
        canceled: false,
        my_rsvp: None,
        going: 1,
        maybe: 0,
        not_going: 0,
    };
    event.event_secret = Some(vec![5u8; 32]);
    event.event_creator = Some(FAKE_DM_JID.to_owned());
    event.event_ballots = vec![(FAKE_DM_JID.to_owned(), crate::EventRsvp::Going)];
    // My own event in the same chat: the edit and cancel
    // targets for the demo, with no answers yet.
    let mut my_event =
        LiveMessage::text("fake-event-mine-1", FAKE_DM_JID, None, "", 1_700_000_285, true);
    my_event.kind = crate::LiveMessageKind::Event {
        name: "Release retrospective".to_owned(),
        description: String::new(),
        start_time: 1_700_172_800,
        end_time: 1_700_176_400,
        location: String::new(),
        join_link: String::new(),
        scheduled_call: true,
        extra_guests: false,
        canceled: false,
        my_rsvp: None,
        going: 0,
        maybe: 0,
        not_going: 0,
    };
    my_event.event_secret = Some(vec![5u8; 32]);
    my_event.event_creator = Some(FAKE_OWN_JID.to_owned());
    let mut photo = LiveMessage::text(
        "fake-photo-1",
        FAKE_DM_JID,
        Some("Sarah Miller".to_owned()),
        "The new living room setup",
        1_700_000_250,
        false,
    );
    photo.kind = crate::LiveMessageKind::Media {
        media: crate::MediaKind::Photo,
        caption: "The new living room setup".to_owned(),
        seconds: 0,
        size_bytes: 182_000,
    };
    // Two more photos straight after the first: consecutive media
    // from one sender is what the stream collapses into an album.
    let mut photo2 = LiveMessage::text(
        "fake-photo-2",
        FAKE_DM_JID,
        Some("Sarah Miller".to_owned()),
        "",
        1_700_000_251,
        false,
    );
    photo2.kind = crate::LiveMessageKind::Media {
        media: crate::MediaKind::Photo,
        caption: String::new(),
        seconds: 0,
        size_bytes: 160_000,
    };
    let mut photo3 = LiveMessage::text(
        "fake-photo-3",
        FAKE_DM_JID,
        Some("Sarah Miller".to_owned()),
        "",
        1_700_000_252,
        false,
    );
    photo3.kind = crate::LiveMessageKind::Media {
        media: crate::MediaKind::Photo,
        caption: String::new(),
        seconds: 0,
        size_bytes: 144_000,
    };
    let mut view_once_video = LiveMessage::text(
        "fake-vo-1",
        FAKE_DM_JID,
        Some("Sarah Miller".to_owned()),
        "",
        1_700_000_270,
        false,
    );
    view_once_video.kind = crate::LiveMessageKind::Media {
        media: crate::MediaKind::Video,
        caption: String::new(),
        seconds: 12,
        size_bytes: 2_400_000,
    };
    view_once_video.view_once = true;
    // A view-once photo beside the video: the sealed
    // special-message row has one sentence per media kind,
    // and the demo seed is where the row is staged.
    let mut view_once_photo = LiveMessage::text(
        "fake-vo-photo-1",
        FAKE_DM_JID,
        Some("Sarah Miller".to_owned()),
        "",
        1_700_000_265,
        false,
    );
    view_once_photo.kind = crate::LiveMessageKind::Media {
        media: crate::MediaKind::Photo,
        caption: String::new(),
        seconds: 0,
        size_bytes: 210_000,
    };
    view_once_photo.view_once = true;
    // An undecryptable placeholder: no body, the dedicated
    // kind, exactly what the live path files when the wire
    // reports a message it could not decrypt.
    let mut undecryptable = LiveMessage::text(
        "fake-unavailable-1",
        FAKE_DM_JID,
        Some("Sarah Miller".to_owned()),
        "",
        1_700_000_272,
        false,
    );
    undecryptable.kind = crate::LiveMessageKind::Unavailable;
    vec![
        LiveMessage::text(
            "fake-1",
            FAKE_DM_JID,
            Some("Sarah Miller".to_owned()),
            "Hello! This is a message from test mode, not real WhatsApp.",
            1_700_000_100,
            false,
        ),
        LiveMessage::text(
            "fake-2",
            FAKE_DM_JID,
            None,
            "Sure, this is my reply (local echo)",
            1_700_000_200,
            true,
        ),
        photo,
        photo2,
        photo3,
        poll,
        view_once_photo,
        view_once_video,
        undecryptable,
        link,
        event,
        my_event,
        LiveMessage::text(
            "fake-promo-1",
            FAKE_DM_JID,
            Some("Sarah Miller".to_owned()),
            "PROMO: this message will be revoked again.",
            1_700_000_290,
            false,
        ),
        LiveMessage::text(
            "fake-3",
            FAKE_DM_JID,
            Some("Sarah Miller".to_owned()),
            "Sure, I'll send the notes in a bit",
            1_700_000_300,
            false,
        ),
    ]
}

/// The scripted messages of the two easter-egg DMs (Dexter
/// Morgan and Lorne Malvo), part of the standard roster: a
/// Miami Metro blood spatter analyst who spends his weekends
/// on a boat, and a drifter who solves people's problems.
/// Their threads run in late November 2026, so the summer's
/// World Cup is behind them and Christmas 2026 is a few weeks
/// ahead, like the rest of the demo world's present day.
#[must_use]
pub fn scripted_easter_egg_messages() -> Vec<LiveMessage> {
    vec![
        LiveMessage::text(
            "fake-dexter-1",
            FAKE_DEXTER_JID,
            Some("Dexter Morgan".to_owned()),
            "The lab is quiet today. Three reports done before lunch, which never happens.",
            1_795_788_000,
            false,
        ),
        LiveMessage::text(
            "fake-dexter-2",
            FAKE_DEXTER_JID,
            None,
            "Enjoy it while it lasts. Boat this weekend?",
            1_795_788_300,
            true,
        ),
        LiveMessage::text(
            "fake-dexter-3",
            FAKE_DEXTER_JID,
            Some("Dexter Morgan".to_owned()),
            "Saturday, if the weather holds. Early start, back before the heat. \
             The bay is empty at dawn, it is the best part of the week.",
            1_795_788_900,
            false,
        ),
        LiveMessage::text(
            "fake-dexter-4",
            FAKE_DEXTER_JID,
            Some("Dexter Morgan".to_owned()),
            "Took her out at first light. Flat water all the way past the causeway.",
            1_795_957_200,
            false,
        ),
        LiveMessage::text(
            "fake-dexter-5",
            FAKE_DEXTER_JID,
            None,
            "Jealous. We are still arguing about Christmas plans here.",
            1_795_957_500,
            true,
        ),
        LiveMessage::text(
            "fake-dexter-6",
            FAKE_DEXTER_JID,
            Some("Dexter Morgan".to_owned()),
            "Debra has decided we are doing a tree this year. A real one. \
             She has already bought lights.",
            1_795_958_100,
            false,
        ),
        LiveMessage::text(
            "fake-dexter-7",
            FAKE_DEXTER_JID,
            Some("Dexter Morgan".to_owned()),
            "Christmas is twenty-six days out and she is treating it like an operation.",
            1_795_958_400,
            false,
        ),
        LiveMessage::text(
            "fake-dexter-8",
            FAKE_DEXTER_JID,
            None,
            "Miami survived the World Cup summer, it can survive Debra's Christmas operation.",
            1_796_002_800,
            true,
        ),
        LiveMessage::text(
            "fake-dexter-9",
            FAKE_DEXTER_JID,
            Some("Dexter Morgan".to_owned()),
            "The summer was something. Half the lab volunteered at the stadium \
             events just for the overtime. The city is only now back to normal.",
            1_796_006_400,
            false,
        ),
        LiveMessage::text(
            "fake-dexter-10",
            FAKE_DEXTER_JID,
            Some("Dexter Morgan".to_owned()),
            "If your Christmas plans fall through, there is a seat on the boat \
             on the 26th. Sunrise, no tinsel.",
            1_796_007_000,
            false,
        ),
        LiveMessage::text(
            "fake-malvo-1",
            FAKE_MALVO_JID,
            Some("Lorne Malvo".to_owned()),
            "We met at the rental counter last month. You said to reach out if I \
             was ever back in town. I am back in town.",
            1_795_705_200,
            false,
        ),
        LiveMessage::text(
            "fake-malvo-2",
            FAKE_MALVO_JID,
            None,
            "That was fast. How long are you staying?",
            1_795_705_500,
            true,
        ),
        LiveMessage::text(
            "fake-malvo-3",
            FAKE_MALVO_JID,
            Some("Lorne Malvo".to_owned()),
            "Depends on the work. A man here has a problem with his brother-in-law \
             and a boat they co-own. People sign papers when things are good and \
             read them when things are bad.",
            1_795_706_100,
            false,
        ),
        LiveMessage::text(
            "fake-malvo-4",
            FAKE_MALVO_JID,
            Some("Lorne Malvo".to_owned()),
            "Settled the boat matter. Amazing how reasonable people get when you \
             lay out every version of how a thing can end.",
            1_795_881_600,
            false,
        ),
        LiveMessage::text(
            "fake-malvo-5",
            FAKE_MALVO_JID,
            None,
            "Remind me never to co-own anything.",
            1_795_881_900,
            true,
        ),
        LiveMessage::text(
            "fake-malvo-6",
            FAKE_MALVO_JID,
            Some("Lorne Malvo".to_owned()),
            "A fellow I know ran a risk seminar in June, right when the World Cup \
             crowds were passing through his town. Said half the country was \
             watching soccer and the other half was pretending it always had.",
            1_795_975_200,
            false,
        ),
        LiveMessage::text(
            "fake-malvo-7",
            FAKE_MALVO_JID,
            None,
            "Are you around for Christmas, or does the work move you on?",
            1_796_003_100,
            true,
        ),
        LiveMessage::text(
            "fake-malvo-8",
            FAKE_MALVO_JID,
            Some("Lorne Malvo".to_owned()),
            "I will be wherever the next problem is. But I like Christmas. Lights \
             on houses, people being kind on a schedule. If I am still here on \
             the 25th, I will bring the pie.",
            1_796_006_100,
            false,
        ),
        LiveMessage::text(
            "fake-malvo-9",
            FAKE_MALVO_JID,
            Some("Lorne Malvo".to_owned()),
            "That is a promise, by the way. I always keep the small ones.",
            1_796_006_700,
            false,
        ),
    ]
}

/// The scripted messages of the lock-fixture chats (the
/// locked DM and the blocked promo DM), delivered with the
/// linked script under the same gate as the chats
/// themselves.
#[must_use]
pub fn scripted_lock_fixture_messages() -> Vec<LiveMessage> {
    vec![
        LiveMessage::text(
            "fake-locked-1",
            FAKE_LOCKED_DM_JID,
            Some("Emma Collins".to_owned()),
            "Moved the house paperwork to the drawer by the door",
            1_700_000_240,
            false,
        ),
        LiveMessage::text(
            "fake-locked-2",
            FAKE_LOCKED_DM_JID,
            Some("Emma Collins".to_owned()),
            "The spare key is under the blue pot",
            1_700_000_250,
            false,
        ),
        LiveMessage::text(
            "fake-promo-9",
            FAKE_PROMO_JID,
            Some("Promo Blast".to_owned()),
            "You won a prize! Claim it now",
            1_699_999_500,
            false,
        ),
    ]
}

/// The scripted messages for the bidi fixture (an Arabic and
/// a Hebrew DM), delivered with the linked script under the
/// same gate as the chats themselves.
#[must_use]
pub fn scripted_bidi_fixture_messages() -> Vec<LiveMessage> {
    vec![
        LiveMessage::text(
            "fake-bidi-ar-1",
            FAKE_BIDI_AR_JID,
            Some("Layla Haddad".to_owned()),
            "مرحبا! وصلت الملفات، شكرا لك",
            1_700_000_240,
            false,
        ),
        LiveMessage::text(
            "fake-bidi-ar-2",
            FAKE_BIDI_AR_JID,
            Some("Layla Haddad".to_owned()),
            "سنلتقي غدا at 5 قرب المكتبة، والمبلغ 1234 ريال جاهز",
            1_700_000_260,
            false,
        ),
        LiveMessage::text(
            "fake-bidi-he-1",
            FAKE_BIDI_HE_JID,
            Some("Noa Levi".to_owned()),
            "שלום עולם, ההודעה הזו בעברית",
            1_700_000_245,
            false,
        ),
        LiveMessage::text(
            "fake-bidi-he-2",
            FAKE_BIDI_HE_JID,
            Some("Noa Levi".to_owned()),
            "פגישה tomorrow ב-9 בבוקר",
            1_700_000_255,
            false,
        ),
    ]
}

/// The scripted messages of the stress DM (stress-fixture
/// gate only): adversarial layout content for visual QA of
/// the conversation stream. Every message is a case a real
/// chat can produce and a bubble must survive without
/// clipping: unbroken tokens, multi-paragraph text, long
/// quotes, RTL runs, emoji-only messages, long media
/// captions and file names, long interactive labels, an
/// order card, and a crowded reaction row.
#[must_use]
pub fn scripted_stress_messages() -> Vec<LiveMessage> {
    let name = Some(FAKE_STRESS_NAME.to_owned());
    let long_token = format!("https://example.com/{}", "a".repeat(180));
    let long_prose = "The community hall booking is confirmed for the whole weekend, \
        and the caretaker said we can arrive from seven in the morning to set up \
        the tables, the projector, and the coffee station before the first \
        workshop starts, as long as we leave the kitchen exactly as we found it \
        and take the recycling out on Sunday evening when the last session ends, \
        because another group has the hall on Monday morning and they complained \
        last time about the chairs being stacked in the wrong room.";
    let mut quote_long = LiveMessage::text(
        "fake-stress-5",
        FAKE_STRESS_JID,
        None,
        "Agreed, let us book it today.",
        1_700_000_640,
        true,
    );
    quote_long.quoted_sender = name.clone();
    quote_long.quoted_body = Some(long_prose.to_owned());
    let mut quote_token = LiveMessage::text(
        "fake-stress-6",
        FAKE_STRESS_JID,
        name.clone(),
        "That link again, for the record.",
        1_700_000_650,
        false,
    );
    quote_token.quoted_sender = name.clone();
    quote_token.quoted_body = Some(long_token.clone());
    let mut voice = LiveMessage::text(
        "fake-stress-11",
        FAKE_STRESS_JID,
        name.clone(),
        "Voice message",
        1_700_000_700,
        false,
    );
    voice.kind = crate::LiveMessageKind::Media {
        media: crate::MediaKind::Voice,
        caption: String::new(),
        seconds: 75,
        size_bytes: 912_000,
    };
    let audio_name =
        "Interview-recording-session-12-final-mix-unedited-take-three-with-room-tone.mp3";
    let mut audio = LiveMessage::text(
        "fake-stress-12",
        FAKE_STRESS_JID,
        name.clone(),
        audio_name,
        1_700_000_710,
        false,
    );
    audio.kind = crate::LiveMessageKind::Media {
        media: crate::MediaKind::Audio,
        caption: audio_name.to_owned(),
        seconds: 245,
        size_bytes: 5_900_000,
    };
    let doc_name = "Quarterly-financial-report-2026-final-version-revised-approved-signed-copy.pdf";
    let mut document = LiveMessage::text(
        "fake-stress-13",
        FAKE_STRESS_JID,
        name.clone(),
        doc_name,
        1_700_000_720,
        false,
    );
    document.kind = crate::LiveMessageKind::Media {
        media: crate::MediaKind::Document,
        caption: doc_name.to_owned(),
        seconds: 0,
        size_bytes: 4_800_000,
    };
    let long_caption = "The whole crew at the summit marker after the last climb of the \
        season, with the valley, the lake, the old lighthouse, and three very tired \
        dogs in the back row, taken minutes before the weather turned.";
    let mut photo = LiveMessage::text(
        "fake-stress-14",
        FAKE_STRESS_JID,
        name.clone(),
        long_caption,
        1_700_000_730,
        false,
    );
    photo.kind = crate::LiveMessageKind::Media {
        media: crate::MediaKind::Photo,
        caption: long_caption.to_owned(),
        seconds: 0,
        size_bytes: 3_400_000,
    };
    let mut video = LiveMessage::text(
        "fake-stress-15",
        FAKE_STRESS_JID,
        None,
        long_caption,
        1_700_000_740,
        true,
    );
    video.kind = crate::LiveMessageKind::Media {
        media: crate::MediaKind::Video,
        caption: long_caption.to_owned(),
        seconds: 95,
        size_bytes: 18_200_000,
    };
    let mut sticker = LiveMessage::text(
        "fake-stress-16",
        FAKE_STRESS_JID,
        name.clone(),
        "Sticker",
        1_700_000_750,
        false,
    );
    sticker.kind = crate::LiveMessageKind::Media {
        media: crate::MediaKind::Sticker,
        caption: String::new(),
        seconds: 0,
        size_bytes: 84_000,
    };
    let mut poll = LiveMessage::text(
        "fake-stress-17",
        FAKE_STRESS_JID,
        name.clone(),
        "",
        1_700_000_760,
        false,
    );
    poll.kind = crate::LiveMessageKind::Poll {
        question: "Which of the proposed weekends should we pick for the annual \
            neighborhood cleanup, the tool library inventory, and the shared \
            garden replanting day?"
            .to_owned(),
        options: vec![
            ("The first weekend of next month, starting early on Saturday morning".to_owned(), 4),
            ("The second weekend, with the rain date held on the Sunday after".to_owned(), 2),
            ("The last weekend of the month, combined with the street festival".to_owned(), 7),
            ("Split it across two weekends so nobody has to give up a full day".to_owned(), 1),
        ],
        multiple: true,
        my_votes: Vec::new(),
        correct: None,
    };
    poll.poll_secret = Some(vec![0xFA; 32]);
    poll.poll_creator = Some(FAKE_STRESS_JID.to_owned());
    let mut event = LiveMessage::text(
        "fake-stress-18",
        FAKE_STRESS_JID,
        name.clone(),
        "",
        1_700_000_770,
        false,
    );
    event.kind = crate::LiveMessageKind::Event {
        name: "Annual general meeting of the neighborhood association, the tool \
            library collective, and the community garden committee"
            .to_owned(),
        description: "Agenda: the yearly budget, the roof repair quotes, the new \
            booking rules for the hall, and the election of two board members. \
            Please read the attached report before the meeting so the discussion \
            can stay short."
            .to_owned(),
        start_time: 1_700_345_600,
        end_time: 1_700_352_800,
        location: "Community hall, second floor, Jalan Merdeka Raya number 128, \
            next to the old post office and across from the central market"
            .to_owned(),
        join_link: String::new(),
        scheduled_call: false,
        extra_guests: true,
        canceled: false,
        my_rsvp: None,
        going: 3,
        maybe: 1,
        not_going: 0,
    };
    event.event_secret = Some(vec![5u8; 32]);
    event.event_creator = Some(FAKE_STRESS_JID.to_owned());
    let mut buttons = LiveMessage::text(
        "fake-stress-19",
        FAKE_STRESS_JID,
        name.clone(),
        "The courier could not deliver the parcel today because the gate was \
            locked. How should we proceed with the delivery tomorrow?",
        1_700_000_780,
        false,
    );
    buttons.kind = crate::LiveMessageKind::Buttons {
        footer: "Choose one option; the courier sees your answer right away.".to_owned(),
        flavor: crate::LiveButtonsFlavor::Buttons,
        buttons: vec![
            crate::LiveButton {
                id: "1".to_owned(),
                text: "Deliver to the front desk instead".to_owned(),
                action: None,
                index: 0,
            },
            crate::LiveButton {
                id: "2".to_owned(),
                text: "Leave it with the neighbor at number 12".to_owned(),
                action: None,
                index: 1,
            },
            crate::LiveButton {
                id: "3".to_owned(),
                text: "Reschedule to next week, same time".to_owned(),
                action: None,
                index: 2,
            },
        ],
    };
    let mut list = LiveMessage::text(
        "fake-stress-20",
        FAKE_STRESS_JID,
        name.clone(),
        "Workshop registration",
        1_700_000_790,
        false,
    );
    list.kind = crate::LiveMessageKind::ListMsg {
        description: "Pick the session you want to attend. Every session includes \
            materials, lunch, and a certificate, and places are limited to twenty \
            participants per room."
            .to_owned(),
        button_label: "See all available sessions".to_owned(),
        footer: "Registration closes on Friday evening.".to_owned(),
        sections: vec![crate::LiveListSection {
            title: "Saturday sessions in the main hall".to_owned(),
            rows: vec![
                crate::LiveListRow {
                    id: "1".to_owned(),
                    title: "Introduction to woodworking for complete beginners".to_owned(),
                    description: "Tools, safety, and your first cutting board".to_owned(),
                },
                crate::LiveListRow {
                    id: "2".to_owned(),
                    title: "Advanced joinery and furniture restoration workshop".to_owned(),
                    description: "Bring a small piece of furniture to work on".to_owned(),
                },
            ],
        }],
    };
    let mut carousel = LiveMessage::text(
        "fake-stress-21",
        FAKE_STRESS_JID,
        name.clone(),
        "",
        1_700_000_800,
        false,
    );
    carousel.kind = crate::LiveMessageKind::Carousel {
        body: "This month's featured rentals from the tool library, all serviced \
            and ready to borrow for up to two weeks at a time:"
            .to_owned(),
        cards: vec![
            crate::LiveCard {
                title: "Professional pressure washer with the extended lance".to_owned(),
                body: "Suitable for driveways, fences, and the community hall's \
                    outer walls; includes detergent tank and two nozzles."
                    .to_owned(),
                image: None,
                buttons: vec!["Reserve this item for next weekend".to_owned()],
            },
            crate::LiveCard {
                title: "Twelve-person event tent with side walls".to_owned(),
                body: "Sets up in about twenty minutes with two people; stakes, \
                    ropes, and a repair kit are in the bag."
                    .to_owned(),
                image: None,
                buttons: vec!["Check availability".to_owned(), "See the setup guide".to_owned()],
            },
        ],
    };
    let mut order = LiveMessage::text(
        "fake-stress-22",
        FAKE_STRESS_JID,
        name.clone(),
        "Order for the community kitchen restock: rice, cooking oil, coffee, \
            tea, sugar, flour, eggs, vegetables, chicken, spices, cleaning \
            supplies, and paper goods for the whole month.",
        1_700_000_810,
        false,
    );
    order.kind = crate::LiveMessageKind::Order {
        order_id: "fake-stress-order".to_owned(),
        token: concat!("fake-stress", "-token").to_owned(),
        item_count: 12,
        total_amount_1000: 1_250_000_000,
        currency: "IDR".to_owned(),
        status: "INQUIRY".to_owned(),
    };
    let mut contact = LiveMessage::text(
        "fake-stress-23",
        FAKE_STRESS_JID,
        name.clone(),
        "",
        1_700_000_820,
        false,
    );
    contact.kind = crate::LiveMessageKind::Contact {
        name: FAKE_STRESS_NAME.to_owned(),
        phone: "Contact card shared by Alexandria, including her work number".to_owned(),
    };
    let mut location = LiveMessage::text(
        "fake-stress-24",
        FAKE_STRESS_JID,
        name.clone(),
        "",
        1_700_000_830,
        false,
    );
    location.kind = crate::LiveMessageKind::Location {
        name: "The old lighthouse at the end of the harbor breakwater, past the \
            fish market and the ferry terminal, Balikpapan"
            .to_owned(),
        latitude: -1.2768,
        longitude: 116.8312,
    };
    let mut link = LiveMessage::text(
        "fake-stress-25",
        FAKE_STRESS_JID,
        name.clone(),
        "Full write-up here: https://example.com/reports/annual-neighborhood-report-2026",
        1_700_000_840,
        false,
    );
    link.link_preview = Some(crate::LivePreview {
        title: "Annual neighborhood report 2026: everything the association did, \
            spent, repaired, planted, and planned over the last twelve months"
            .to_owned(),
        description: "A complete record of the year's meetings, budgets, repair \
            work, garden harvests, tool library lending statistics, and the plans \
            the board approved for next year, with photos and charts throughout."
            .to_owned(),
        url: "https://example.com/reports/annual-neighborhood-report-2026".to_owned(),
        thumbnail: None,
    });
    let mut reacted = LiveMessage::text(
        "fake-stress-26",
        FAKE_STRESS_JID,
        name.clone(),
        "We passed the inspection, the hall is ours for another year.",
        1_700_000_850,
        false,
    );
    reacted.reactions = vec![
        ("👍".to_owned(), 128),
        ("❤️".to_owned(), 96),
        ("🎉".to_owned(), 54),
        ("🙏".to_owned(), 12),
        ("😮".to_owned(), 3),
    ];
    let mut flagged = LiveMessage::text(
        "fake-stress-27",
        FAKE_STRESS_JID,
        None,
        "Minutes from the last meeting are in the shared folder, under the \
            longest file name anyone has ever given a document.",
        1_700_000_860,
        true,
    );
    flagged.edited = true;
    flagged.forwarded = true;
    flagged.starred = true;
    let mut buttons_long = LiveMessage::text(
        "fake-stress-28",
        FAKE_STRESS_JID,
        name.clone(),
        "One more choice, with much longer labels this time:",
        1_700_000_870,
        false,
    );
    buttons_long.kind = crate::LiveMessageKind::Buttons {
        footer: "The caretaker answers in the evening, usually after the last \
            booking of the day is done."
            .to_owned(),
        buttons: vec![
            crate::LiveButton {
                id: "1".to_owned(),
                text: "Reserve the community hall for the whole weekend, including \
                    setup on Friday and cleanup on Monday morning"
                    .to_owned(),
                action: None,
                index: 0,
            },
            crate::LiveButton {
                id: "2".to_owned(),
                text: "Ask the caretaker about the deposit, the keys, and the \
                    parking arrangement first"
                    .to_owned(),
                action: None,
                index: 1,
            },
            crate::LiveButton { id: "3".to_owned(), text: "Cancel".to_owned(), action: None, index: 2 },
        ],
        flavor: crate::LiveButtonsFlavor::Buttons,
    };
    let mut list_long = LiveMessage::text(
        "fake-stress-29",
        FAKE_STRESS_JID,
        name.clone(),
        "Sessions with long section names",
        1_700_000_880,
        false,
    );
    list_long.kind = crate::LiveMessageKind::ListMsg {
        description: "Every section and row below carries a deliberately long \
            text, so the stacked lines have to wrap."
            .to_owned(),
        button_label: "See all available sessions for the autumn term".to_owned(),
        footer: "Registration closes on Friday evening before the term starts; \
            late entries go to the waiting list."
            .to_owned(),
        sections: vec![crate::LiveListSection {
            title: "Saturday sessions in the main hall and the adjoining \
                workshop rooms"
                .to_owned(),
            rows: vec![
                crate::LiveListRow {
                    id: "1".to_owned(),
                    title: "Introduction to woodworking for complete beginners \
                        who have never held a saw"
                        .to_owned(),
                    description: "Tools, safety, and your first cutting board, \
                        plus sharpening and care"
                        .to_owned(),
                },
                crate::LiveListRow {
                    id: "2".to_owned(),
                    title: "Advanced joinery and furniture restoration workshop \
                        for returning students"
                        .to_owned(),
                    description: "Bring a small piece of furniture to work on \
                        and your own clamps if you have them"
                        .to_owned(),
                },
            ],
        }],
    };
    vec![
        LiveMessage::text(
            "fake-stress-1",
            FAKE_STRESS_JID,
            name.clone(),
            &long_token,
            1_700_000_600,
            false,
        ),
        LiveMessage::text(
            "fake-stress-2",
            FAKE_STRESS_JID,
            None,
            format!("ticket{}", "X7".repeat(90)),
            1_700_000_610,
            true,
        ),
        LiveMessage::text(
            "fake-stress-3",
            FAKE_STRESS_JID,
            name.clone(),
            "First paragraph: the ferry was two hours late, so we missed the \
             morning market entirely.\n\nSecond paragraph: by the time we got \
             there, the fish stalls were nearly empty and the vegetable sellers \
             were already packing up.\n\nThird paragraph: we bought what was \
             left, cooked it at the hall, and nobody complained.\n\nFourth \
             paragraph: next time we take the early boat, no matter what the \
             weather looks like at dawn.",
            1_700_000_620,
            false,
        ),
        LiveMessage::text(
            "fake-stress-4",
            FAKE_STRESS_JID,
            name.clone(),
            long_prose,
            1_700_000_630,
            false,
        ),
        quote_long,
        quote_token,
        LiveMessage::text(
            "fake-stress-7",
            FAKE_STRESS_JID,
            name.clone(),
            "😀😃😄😁😆",
            1_700_000_660,
            false,
        ),
        LiveMessage::text(
            "fake-stress-8",
            FAKE_STRESS_JID,
            name.clone(),
            "🎉🎉🎉 we did it, the whole team, every single one of us 🎉🎉🎉",
            1_700_000_670,
            false,
        ),
        LiveMessage::text(
            "fake-stress-9",
            FAKE_STRESS_JID,
            name.clone(),
            "مرحبا بالجميع، الاجتماع القادم سيكون يوم السبت في القاعة الكبيرة، \
             وسنناقش الميزانية السنوية وخطة الإصلاحات والجدول الجديد للأنشطة، \
             لذا يرجى قراءة التقرير قبل الحضور وإحضار أي مقترحات مكتوبة",
            1_700_000_680,
            false,
        ),
        LiveMessage::text(
            "fake-stress-10",
            FAKE_STRESS_JID,
            name.clone(),
            "הפגישה הבאה תתקיים ביום שבת בבוקר באולם הקהילה, ונדון בה את התקציב \
             השנתי, את תוכנית התיקונים, ואת לוח הזמנים החדש של הפעילויות, אז \
             בבקשה לקרוא את הדוח לפני שמגיעים ולהביא הצעות כתובות",
            1_700_000_690,
            false,
        ),
        voice,
        audio,
        document,
        photo,
        video,
        sticker,
        poll,
        event,
        buttons,
        list,
        carousel,
        order,
        contact,
        location,
        link,
        reacted,
        flagged,
        buttons_long,
        list_long,
    ]
}

/// The stress additions to the group chat (stress-fixture
/// gate only): bubbles from a sender with a very long name,
/// so group sender labels and group quote blocks face the
/// same adversarial content as the stress DM.
#[must_use]
pub fn scripted_stress_group_messages() -> Vec<LiveMessage> {
    let mut quote = LiveMessage::text(
        "fake-stress-g3",
        FAKE_GROUP_JID,
        Some("Mike Johnson".to_owned()),
        "Seconded.",
        1_700_000_720,
        false,
    );
    quote.quoted_sender = Some(FAKE_STRESS_NAME.to_owned());
    quote.quoted_body = Some(
        "The community hall booking is confirmed for the whole weekend, and the \
         caretaker said we can arrive from seven in the morning to set up."
            .to_owned(),
    );
    vec![
        LiveMessage::text(
            "fake-stress-g1",
            FAKE_GROUP_JID,
            Some(FAKE_STRESS_NAME.to_owned()),
            "Hello everyone, I booked the hall for the whole weekend and the \
             caretaker confirmed we can set up from seven in the morning.",
            1_700_000_700,
            false,
        ),
        LiveMessage::text(
            "fake-stress-g2",
            FAKE_GROUP_JID,
            Some(FAKE_STRESS_NAME.to_owned()),
            format!("https://example.com/{}", "b".repeat(150)),
            1_700_000_710,
            false,
        ),
        quote,
    ]
}

/// The scripted messages for the group chat: a location share, a
/// received carousel sample, a contact card, a group event, and
/// received buttons and list samples.
#[must_use]
pub(crate) fn scripted_group_messages() -> Vec<LiveMessage> {
    let mut location = LiveMessage::text(
        "fake-loc-1",
        FAKE_GROUP_JID,
        Some("Mike Johnson".to_owned()),
        "",
        1_700_000_150,
        false,
    );
    location.kind = crate::LiveMessageKind::Location {
        name: "Central Park, New York".to_owned(),
        latitude: 40.7812,
        longitude: -73.9665,
    };
    let mut carousel = LiveMessage::text(
        "fake-carousel-1",
        FAKE_GROUP_JID,
        Some("Mike Johnson".to_owned()),
        "",
        1_700_000_180,
        false,
    );
    carousel.kind = crate::LiveMessageKind::Carousel {
        body: "This week's data plan picks:".to_owned(),
        cards: vec![
            crate::LiveCard {
                title: "10 GB plan".to_owned(),
                body: "Valid 30 days, all networks.".to_owned(),
                image: None,
                buttons: vec!["Detail".to_owned()],
            },
            crate::LiveCard {
                title: "25 GB plan".to_owned(),
                body: "Valid 30 days + bonus night quota.".to_owned(),
                image: None,
                buttons: vec!["Detail".to_owned(), "Buy".to_owned()],
            },
        ],
    };
    let mut contact = LiveMessage::text(
        "fake-contact-1",
        FAKE_GROUP_JID,
        Some("Mike Johnson".to_owned()),
        "",
        1_700_000_210,
        false,
    );
    contact.kind = crate::LiveMessageKind::Contact {
        name: "Emma Wilson".to_owned(),
        phone: "Contact card shared by Mike".to_owned(),
    };
    // Mike's group event: three scripted ballots (Mike and
    // Emma going, Sarah maybe) with tallies that agree with
    // them, so the group card shows a real aggregation.
    let mut event = LiveMessage::text(
        "fake-event-group-1",
        FAKE_GROUP_JID,
        Some("Mike Johnson".to_owned()),
        "",
        1_700_000_220,
        false,
    );
    event.kind = crate::LiveMessageKind::Event {
        name: "Sunday hike".to_owned(),
        description: "Trailhead at the north gate; bring water.".to_owned(),
        start_time: 1_700_259_200,
        end_time: 1_700_280_000,
        location: "North gate trailhead".to_owned(),
        join_link: String::new(),
        scheduled_call: false,
        extra_guests: false,
        canceled: false,
        my_rsvp: None,
        going: 2,
        maybe: 1,
        not_going: 0,
    };
    event.event_secret = Some(vec![5u8; 32]);
    event.event_creator = Some("10000000004@s.whatsapp.net".to_owned());
    event.event_ballots = vec![
        ("10000000004@s.whatsapp.net".to_owned(), crate::EventRsvp::Going),
        ("10000000007@s.whatsapp.net".to_owned(), crate::EventRsvp::Going),
        (FAKE_DM_JID.to_owned(), crate::EventRsvp::Maybe),
    ];
    // Received interactive samples: a buttons
    // message from Sarah and a list message from Mike, so the
    // answer surfaces are exercisable in demo mode.
    let mut buttons_msg = LiveMessage::text(
        "fake-buttons-1",
        FAKE_GROUP_JID,
        Some("Sarah Miller".to_owned()),
        "Lunch on Friday?",
        1_700_000_240,
        false,
    );
    buttons_msg.kind = crate::LiveMessageKind::Buttons {
        footer: "Tap to answer".to_owned(),
        flavor: crate::LiveButtonsFlavor::Buttons,
        buttons: vec![
            crate::LiveButton { id: "1".to_owned(), text: "Yes".to_owned(), action: None, index: 0 },
            crate::LiveButton { id: "2".to_owned(), text: "No".to_owned(), action: None, index: 1 },
            crate::LiveButton { id: "3".to_owned(), text: "Maybe".to_owned(), action: None, index: 2 },
        ],
    };
    // A business template message in the shape carriers send:
    // a markdown body (its title line is a bold span) and one
    // quick-reply button, so the formatted body and the native
    // button row are exercisable in demo mode.
    let mut template_msg = LiveMessage::text(
        "fake-template-1",
        FAKE_GROUP_JID,
        Some("IM3".to_owned()),
        "*ℹ️ Informasi Penggunaan Paket Kamu*\n\nDetail mengenai paket yang aktif \
            pada nomor kamu dapat dicek melalui IM3 Official WhatsApp.\n\nInformasi \
            mencakup nama paket, sisa kuota, masa aktif paket, benefit, dan status \
            paket Lainnya.",
        1_700_000_280,
        false,
    );
    template_msg.kind = crate::LiveMessageKind::Buttons {
        footer: String::new(),
        flavor: crate::LiveButtonsFlavor::Template,
        buttons: vec![crate::LiveButton {
            id: "0".to_owned(),
            text: "Lihat Status Paket".to_owned(),
            action: None,
            index: 0,
        }],
    };
    // A native-flow interactive message: a quick reply and a
    // link button over a markdown body.
    let mut interactive_msg = LiveMessage::text(
        "fake-interactive-1",
        FAKE_GROUP_JID,
        Some("IM3".to_owned()),
        "Ada *promo baru* untuk nomor kamu, cek sebelum masa berlakunya habis.",
        1_700_000_300,
        false,
    );
    interactive_msg.kind = crate::LiveMessageKind::Buttons {
        footer: String::new(),
        flavor: crate::LiveButtonsFlavor::Interactive,
        buttons: vec![
            crate::LiveButton {
                id: "promo-1".to_owned(),
                text: "Kirim promonya".to_owned(),
                action: None,
                index: 0,
            },
            crate::LiveButton {
                id: String::new(),
                text: "Lihat di situs IM3".to_owned(),
                action: Some(crate::LiveButtonAction::Url("https://www.im3.id".to_owned())),
                index: 1,
            },
        ],
    };
    // A business list message: one opener button over priced
    // rows, so the selection sheet is exercisable in demo mode.
    let mut promo_list_msg = LiveMessage::text(
        "fake-list-2",
        FAKE_GROUP_JID,
        Some("IM3".to_owned()),
        "Cek berbagai paket HOT PROMO yang pas untuk mu 💛",
        1_700_000_320,
        false,
    );
    promo_list_msg.kind = crate::LiveMessageKind::ListMsg {
        description: String::new(),
        button_label: "Pilih Paket".to_owned(),
        footer: String::new(),
        sections: vec![crate::LiveListSection {
            title: "Paket HOT PROMO".to_owned(),
            rows: vec![
                crate::LiveListRow {
                    id: "fi-50".to_owned(),
                    title: "Freedom Internet 50GB".to_owned(),
                    description: "Rp75.000, masa aktif 30 hari".to_owned(),
                },
                crate::LiveListRow {
                    id: "fi-100".to_owned(),
                    title: "Freedom Internet 100GB".to_owned(),
                    description: "Rp125.000, masa aktif 30 hari".to_owned(),
                },
            ],
        }],
    };
    let mut list_msg = LiveMessage::text(
        "fake-list-1",
        FAKE_GROUP_JID,
        Some("Mike Johnson".to_owned()),
        "Pick a meeting slot",
        1_700_000_260,
        false,
    );
    list_msg.kind = crate::LiveMessageKind::ListMsg {
        description: "All times are local.".to_owned(),
        button_label: "See slots".to_owned(),
        footer: String::new(),
        sections: vec![crate::LiveListSection {
            title: "Friday".to_owned(),
            rows: vec![
                crate::LiveListRow {
                    id: "1".to_owned(),
                    title: "09:00".to_owned(),
                    description: "Right after standup".to_owned(),
                },
                crate::LiveListRow {
                    id: "2".to_owned(),
                    title: "13:00".to_owned(),
                    description: "After lunch".to_owned(),
                },
            ],
        }],
    };
    vec![
        location,
        carousel,
        contact,
        event,
        buttons_msg,
        list_msg,
        template_msg,
        interactive_msg,
        promo_list_msg,
    ]
}

/// The scripted older-history pages for the DM chat, keyed by
/// the anchor message the app asks older-than. Each page is
/// (messages in timestamp order, end_of_history). The first
/// page answers the linked script's oldest message; the second
/// page answers the first page's oldest and ends the history.
/// Any other anchor (and any other chat) gets an empty,
/// history-ending page: the fake's world is finite and says so.
pub(super) fn older_page(chat_jid: &str, anchor_id: &str) -> (Vec<LiveMessage>, bool) {
    if chat_jid != FAKE_DM_JID {
        return (Vec::new(), true);
    }
    let text = |id: &str, sender: Option<&str>, body: &str, ts: i64, from_me: bool| {
        LiveMessage::text(id, FAKE_DM_JID, sender.map(ToOwned::to_owned), body, ts, from_me)
    };
    match anchor_id {
        "fake-1" => (
            vec![
                text(
                    "fake-old-a1",
                    Some("Sarah Miller"),
                    "Found the old apartment listing, sending it over",
                    1_700_000_020,
                    false,
                ),
                text("fake-old-a2", None, "That one looks promising", 1_700_000_050, true),
                text(
                    "fake-old-a3",
                    Some("Sarah Miller"),
                    "Let me check the commute first",
                    1_700_000_080,
                    false,
                ),
            ],
            false,
        ),
        "fake-old-a1" => (
            vec![
                text(
                    "fake-old-b1",
                    Some("Sarah Miller"),
                    "We met at the workshop last spring",
                    1_699_999_900,
                    false,
                ),
                text("fake-old-b2", None, "Right, the Rust workshop", 1_699_999_950, true),
            ],
            true,
        ),
        _ => (Vec::new(), true),
    }
}

/// One step of the scheduled demo script: an event to emit `at`
/// after the demo links. The script is plain data on purpose, so
/// tests can assert its shape (order, coverage, bounds) without
/// waiting for real time to pass.
#[derive(Debug, Clone, PartialEq)]
pub struct DemoStep {
    /// Delay after the linked script lands.
    pub at: Duration,
    /// The event to emit when the delay elapses.
    pub event: BackendEvent,
}

/// The scheduled incoming-event script the demo backend plays
/// after linking: typing indicators that resolve into messages, a
/// poll collecting votes, reactions landing, a quote reply, a
/// voice note and a photo arriving, and the seeded outgoing
/// message's ticks moving from delivered to read. Message
/// timestamps continue the linked script's clock (its last message
/// sits at 1_700_000_300), one per step offset, so the archive
/// order stays sane. The script is finite by design: it plays
/// once and stops, it never loops.
#[must_use]
pub fn demo_script() -> Vec<DemoStep> {
    const BASE: i64 = 1_700_000_300;
    let step = |secs: u64, event: BackendEvent| DemoStep { at: Duration::from_secs(secs), event };
    // The linked lunch poll collects two votes, reported as vote
    // events the way the real backend reports decrypted votes
    // (tallies are the app's aggregation job, never an upsert).
    let poll_vote = |voter: &str, selected: Vec<usize>| BackendEvent::PollVote {
        chat_jid: FAKE_DM_JID.to_owned(),
        message_id: "fake-poll-1".to_owned(),
        voter_jid: voter.to_owned(),
        from_me: false,
        selected,
    };
    let mut voice = LiveMessage::text(
        "fake-live-4",
        FAKE_GROUP_JID,
        Some("Emma Wilson".to_owned()),
        "",
        BASE + 34,
        false,
    );
    voice.kind = crate::LiveMessageKind::Media {
        media: crate::MediaKind::Voice,
        caption: String::new(),
        seconds: 9,
        size_bytes: 48_000,
    };
    let mut quote = LiveMessage::text(
        "fake-live-5",
        FAKE_DM_JID,
        Some("Sarah Miller".to_owned()),
        "exactly. and ngl, christmas week is gonna eat everyone's leave days",
        BASE + 42,
        false,
    );
    quote.quoted_sender = Some("You".to_owned());
    quote.quoted_body = Some("Sure, this is my reply (local echo)".to_owned());
    let mut photo = LiveMessage::text(
        "fake-live-6",
        FAKE_GROUP_JID,
        Some("Mike Johnson".to_owned()),
        "found the photos from last christmas at the cabin",
        BASE + 50,
        false,
    );
    photo.kind = crate::LiveMessageKind::Media {
        media: crate::MediaKind::Photo,
        caption: "found the photos from last christmas at the cabin".to_owned(),
        seconds: 0,
        size_bytes: 214_000,
    };
    vec![
        step(4, BackendEvent::TypingReceived { chat_jid: FAKE_DM_JID.to_owned(), typing: true }),
        step(
            7,
            BackendEvent::MessageUpsert(LiveMessage::text(
                "fake-live-1",
                FAKE_DM_JID,
                Some("Sarah Miller".to_owned()),
                "the christmas arrival poll is live in the group chat, go vote before it closes fr",
                BASE + 7,
                false,
            )),
        ),
        step(7, BackendEvent::TypingReceived { chat_jid: FAKE_DM_JID.to_owned(), typing: false }),
        step(
            13,
            BackendEvent::MessageUpsert(LiveMessage::text(
                "fake-live-2",
                FAKE_GROUP_JID,
                Some("Mike Johnson".to_owned()),
                "voted. bringing the extra blankets too, the cabin gets cold at night",
                BASE + 13,
                false,
            )),
        ),
        step(19, poll_vote(FAKE_DM_JID, vec![0])),
        step(21, poll_vote("10000000007@s.whatsapp.net", vec![2])),
        step(
            25,
            BackendEvent::ReactionUpdate {
                chat_jid: FAKE_DM_JID.to_owned(),
                message_id: "fake-2".to_owned(),
                actor: "Sarah Miller".to_owned(),
                emoji: "❤️".to_owned(),
            },
        ),
        step(
            31,
            BackendEvent::TypingReceived { chat_jid: FAKE_GROUP_JID.to_owned(), typing: true },
        ),
        step(34, BackendEvent::MessageUpsert(voice)),
        step(
            34,
            BackendEvent::TypingReceived { chat_jid: FAKE_GROUP_JID.to_owned(), typing: false },
        ),
        step(42, BackendEvent::MessageUpsert(quote)),
        step(50, BackendEvent::MessageUpsert(photo)),
        step(
            58,
            BackendEvent::Receipt {
                chat_jid: FAKE_DM_JID.to_owned(),
                message_ids: vec!["fake-2".to_owned()],
                kind: crate::ReceiptKind::Delivered,
                at: BASE + 58,
                actor: None,
            },
        ),
        step(
            72,
            BackendEvent::ReactionUpdate {
                chat_jid: FAKE_GROUP_JID.to_owned(),
                message_id: "fake-live-2".to_owned(),
                actor: "Emma Wilson".to_owned(),
                emoji: "👍".to_owned(),
            },
        ),
        step(
            84,
            BackendEvent::Receipt {
                chat_jid: FAKE_DM_JID.to_owned(),
                message_ids: vec!["fake-2".to_owned()],
                kind: crate::ReceiptKind::Read,
                at: BASE + 84,
                actor: None,
            },
        ),
        step(
            96,
            BackendEvent::MessageUpsert(LiveMessage::text(
                "fake-live-7",
                FAKE_CHANNEL_JID,
                Some("City News".to_owned()),
                "Reminder: the holiday market opens this Saturday on Main Street",
                BASE + 96,
                false,
            )),
        ),
        step(110, BackendEvent::TypingReceived { chat_jid: FAKE_DM_JID.to_owned(), typing: true }),
        step(
            113,
            BackendEvent::MessageUpsert(LiveMessage::text(
                "fake-live-8",
                FAKE_DM_JID,
                Some("Sarah Miller".to_owned()),
                "see you Thursday then, this is gonna hit different",
                BASE + 113,
                false,
            )),
        ),
        step(113, BackendEvent::TypingReceived { chat_jid: FAKE_DM_JID.to_owned(), typing: false }),
    ]
}

/// Defers a Read receipt for a fake send: a send is
/// acknowledged Delivered at once, but Read is a separate,
/// later stage, exactly as on the wire.
pub(super) fn defer_read_receipt(events: EventSink, chat_jid: String, message_id: String, at: i64) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1_500));
        events.emit(BackendEvent::Receipt {
            chat_jid,
            message_ids: vec![message_id],
            kind: crate::ReceiptKind::Read,
            at,
            actor: None,
        });
    });
}

/// Plays [`demo_script`] on its own thread, one event at a time,
/// until the script ends or `alive` drops (backend shutdown).
/// Waits in short slices so a shutdown lands promptly instead of
/// after the current step's full delay.
pub(super) fn demo_script_ticker(
    events: EventSink,
    alive: std::sync::Arc<std::sync::atomic::AtomicBool>,
    rate: u32,
) {
    let rate = rate.max(1);
    let start = std::time::Instant::now();
    for step in demo_script() {
        let at = step.at / rate;
        loop {
            if !alive.load(std::sync::atomic::Ordering::Relaxed) {
                return;
            }
            let remaining = at.saturating_sub(start.elapsed());
            if remaining.is_zero() {
                break;
            }
            std::thread::sleep(remaining.min(Duration::from_millis(100)));
        }
        if !alive.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        events.emit(step.event);
    }
}

pub(super) fn emit_linked_script(
    events: &EventSink,
    call_state: &std::sync::Arc<std::sync::Mutex<FakeCallState>>,
    privacy: &std::collections::BTreeMap<String, String>,
    own_profile: &OwnProfile,
    restriction: Option<crate::AccountRestriction>,
) {
    events.emit(BackendEvent::Connected { account: "Fake account (not WhatsApp)".to_owned() });
    // A scripted restriction lands right after the connect, the
    // same point the real backend's connect-time check reports
    // one, so the app's restriction surface runs identically
    // against both backends.
    if let Some(restriction) = restriction {
        events.emit(BackendEvent::AccountRestricted { restriction });
    }
    // The bot directory's answer (Meta AI fixture only): the
    // offer lands right after the connect, the same point the
    // real backend's connect-time directory fetch reports it.
    if meta_ai_fixture_enabled() {
        events.emit(BackendEvent::MetaAiOffered {
            chat_jid: Some(FAKE_META_AI_JID.to_owned()),
        });
    }
    // The fake has no catch-up to run: its scripted roster IS the
    // synced state, so the sync completes immediately, the same
    // contract the real backend's sync events give the app.
    events.emit(BackendEvent::SyncCompleted);
    for chat in scripted_chats() {
        events.emit(BackendEvent::ChatUpsert(chat));
    }
    for msg in scripted_messages() {
        events.emit(BackendEvent::MessageUpsert(msg));
    }
    for msg in scripted_easter_egg_messages() {
        events.emit(BackendEvent::MessageUpsert(msg));
    }
    for msg in scripted_group_messages() {
        events.emit(BackendEvent::MessageUpsert(msg));
    }
    if marathon_enabled() {
        for msg in scripted_marathon_messages() {
            events.emit(BackendEvent::MessageUpsert(msg));
        }
    }
    if meta_ai_fixture_enabled() {
        for msg in scripted_meta_ai_messages() {
            events.emit(BackendEvent::MessageUpsert(msg));
        }
    }
    if lock_fixture_enabled() {
        for msg in scripted_lock_fixture_messages() {
            events.emit(BackendEvent::MessageUpsert(msg));
        }
    }
    if bidi_fixture_enabled() {
        for msg in scripted_bidi_fixture_messages() {
            events.emit(BackendEvent::MessageUpsert(msg));
        }
    }
    if stress_fixture_enabled() {
        for msg in scripted_stress_messages() {
            events.emit(BackendEvent::MessageUpsert(msg));
        }
        for msg in scripted_stress_group_messages() {
            events.emit(BackendEvent::MessageUpsert(msg));
        }
    }
    if business_fixture_enabled() {
        for msg in scripted_business_messages() {
            events.emit(BackendEvent::MessageUpsert(msg));
        }
        // The business chat's history transfer reported the
        // phone still holds older messages: the boundary the
        // app draws the "use your phone" pill from, delivered
        // the same way the real backend's history translation
        // delivers it.
        events.emit(BackendEvent::HistoryBoundary {
            chat_jid: FAKE_BIZ_JID.to_owned(),
            more_on_phone: true,
        });
        // The account's synced labels and quick replies, as
        // the app-state sync delivers them at connect: the
        // definitions first, then the associations.
        events.emit(BackendEvent::LabelEdited {
            label_id: FAKE_LABEL_URGENT_ID.to_owned(),
            name: Some("Urgent".to_owned()),
            color: Some(5),
            predefined_id: None,
            deleted: false,
        });
        events.emit(BackendEvent::LabelEdited {
            label_id: FAKE_LABEL_VIP_ID.to_owned(),
            name: Some("VIP".to_owned()),
            color: Some(12),
            predefined_id: None,
            deleted: false,
        });
        events.emit(BackendEvent::ChatLabelChanged {
            label_id: FAKE_LABEL_VIP_ID.to_owned(),
            chat_jid: FAKE_BIZ_JID.to_owned(),
            labeled: true,
        });
        events.emit(BackendEvent::ChatLabelChanged {
            label_id: FAKE_LABEL_URGENT_ID.to_owned(),
            chat_jid: FAKE_DM_JID.to_owned(),
            labeled: true,
        });
        events.emit(BackendEvent::MessageLabelChanged {
            label_id: FAKE_LABEL_URGENT_ID.to_owned(),
            chat_jid: FAKE_BIZ_JID.to_owned(),
            message_id: "fake-order-msg-1".to_owned(),
            labeled: true,
        });
        events.emit(BackendEvent::QuickReplyEdited {
            id: "fake-qr-hours".to_owned(),
            shortcut: "hours".to_owned(),
            message: "We are open Monday to Saturday, 8:00 to 17:00.".to_owned(),
            keywords: vec!["open".to_owned(), "opening".to_owned()],
            count: 4,
            deleted: false,
        });
        events.emit(BackendEvent::QuickReplyEdited {
            id: "fake-qr-ship".to_owned(),
            shortcut: "ship".to_owned(),
            message: "Orders ship the next morning by courier.".to_owned(),
            keywords: vec!["delivery".to_owned(), "shipping".to_owned()],
            count: 2,
            deleted: false,
        });
    }
    // The scripted statuses, as the real backend delivers them:
    // live arrivals and history redelivery both surface as
    // StatusReceived, so the linked script (which stands in for
    // a fresh link's history sync) delivers the feed the same
    // way.
    for status in scripted_statuses() {
        events.emit(BackendEvent::StatusReceived { status: Box::new(status) });
    }
    if status_views_fixture_enabled() {
        // The scripted views of my own status, as the real
        // backend delivers them: a read receipt addressed to
        // the broadcast, its actor the viewer.
        for (actor, at) in
            [(FAKE_DM_JID, 1_700_000_300), ("10000000007@s.whatsapp.net", 1_700_000_360)]
        {
            events.emit(BackendEvent::Receipt {
                chat_jid: "status@broadcast".to_owned(),
                message_ids: vec!["fake-status-mine-1".to_owned()],
                kind: crate::ReceiptKind::Read,
                at,
                actor: Some(actor.to_owned()),
            });
        }
        // My own view of Mike's status, made on the phone:
        // the broadcast's read-self receipt.
        events.emit(BackendEvent::Receipt {
            chat_jid: "status@broadcast".to_owned(),
            message_ids: vec!["fake-status-mike-1".to_owned()],
            kind: crate::ReceiptKind::ReadSelf,
            at: 1_700_000_420,
            actor: Some(FAKE_OWN_JID.to_owned()),
        });
        // Emma's statuses muted on the phone: the account's
        // status mute state as app-state sync delivers it.
        events.emit(BackendEvent::StatusMuteChanged {
            author_jid: "10000000007@s.whatsapp.net".to_owned(),
            muted: true,
        });
    }
    // The scripted promo message is deleted for everyone; the
    // app shows the placeholder.
    events.emit(BackendEvent::MessageRevoked {
        chat_jid: FAKE_DM_JID.to_owned(),
        message_id: "fake-promo-1".to_owned(),
    });
    // The account's privacy state, as the real backend reports
    // it after fetching the account's settings.
    events.emit(BackendEvent::PrivacyState(privacy.clone()));
    // The account's saved contacts, as the real backend
    // reports them from its identity book when the book first
    // fills at link time.
    events.emit(BackendEvent::SavedContacts { contacts: scripted_saved_contacts() });
    // The account's own profile, as the real backend reports it
    // after reading the profile back at connect.
    events.emit(BackendEvent::OwnProfile(own_profile.clone()));
    // Baseline blocklist, as the real backend reports it after
    // fetching the account's list at connect: nobody blocked,
    // or the lock fixture's promo sender under its gate.
    events.emit(BackendEvent::Blocklist(if lock_fixture_enabled() {
        vec![FAKE_PROMO_JID.to_owned()]
    } else {
        Vec::new()
    }));
    // One scripted incoming voice call from the DM contact, so
    // the whole call surface (ring, accept, talk, end, log entry)
    // is exercised in test mode without a phone. Registered in
    // the call state first so AcceptCall finds it. The call
    // fixture gate (WHATSHEAVEN_FAKE_CALL) swaps in a video call or
    // a group invitation for the call captures.
    {
        let mut state = call_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.current.is_none() {
            state.counter += 1;
            let call_id = format!("fake-call-{}", state.counter);
            let (mut call, group_jid) = match call_fixture() {
                Some(kind @ ("group" | "group-video")) => {
                    let mut call = FakeCall::plain(
                        call_id.clone(),
                        FAKE_GROUP_JID.to_owned(),
                        false,
                        kind == "group-video",
                    );
                    call.group = true;
                    call.participants = scripted_group_participants();
                    (call, Some(FAKE_GROUP_JID.to_owned()))
                }
                Some("video") => {
                    (FakeCall::plain(call_id.clone(), FAKE_DM_JID.to_owned(), false, true), None)
                }
                _ => (FakeCall::plain(call_id.clone(), FAKE_DM_JID.to_owned(), false, false), None),
            };
            call.phase = crate::CallPhase::Ringing;
            let (chat_jid, video) = (call.chat_jid.clone(), call.video);
            state.current = Some(call);
            events.emit(BackendEvent::IncomingCall { call_id, chat_jid, video, group_jid });
        }
    }
    // The scripted peer starts typing after the message flow, so
    // the header typing state is exercised in test mode too.
    events.emit(BackendEvent::TypingReceived { chat_jid: FAKE_DM_JID.to_owned(), typing: true });
}

#[allow(clippy::result_large_err)]
pub(super) fn try_handle_messages(
    ctx: &mut FakeCtx<'_>,
    cmd: BackendCommand,
) -> Result<ArmFlow, BackendCommand> {
    match cmd {
        BackendCommand::WarmChatCache { .. } => {
            // No-op: the fake holds no send caches to
            // warm, and the command is fire-and-forget
            // with no answer event in either backend.
        }
        BackendCommand::SendText { chat_jid, send_id, body, ephemeral_secs, .. } => {
            ctx.sent_counter += 1;
            // A caller-minted ID is honored exactly, the
            // way the real backend sends under it: the
            // confirmation and the echo carry the supplied
            // ID, so the app's binding path is the real one.
            let id = send_id.unwrap_or_else(|| format!("fake-sent-{}", ctx.sent_counter));
            let ts = 1_700_000_300 + i64::try_from(ctx.sent_counter).unwrap_or(0);
            let mut echo =
                LiveMessage::text(id.clone(), chat_jid.clone(), None, body.clone(), ts, true);
            if ephemeral_secs > 0 {
                echo.expires_at = ts + i64::from(ephemeral_secs);
            }
            ctx.events.emit(BackendEvent::MessageSent {
                chat_jid: chat_jid.clone(),
                message_id: id.clone(),
                echo_id: None,
            });
            ctx.events.emit(BackendEvent::MessageUpsert(echo));
            // Receipt stages are separate:
            // Delivered now, Read deferred.
            ctx.events.emit(BackendEvent::Receipt {
                chat_jid: chat_jid.clone(),
                message_ids: vec![id.clone()],
                kind: crate::ReceiptKind::Delivered,
                at: ts,
                actor: None,
            });
            defer_read_receipt(ctx.events.clone(), chat_jid.clone(), id, ts);
            if chat_jid == FAKE_META_AI_JID {
                // The assistant's streamed answer, the way the
                // real backend files it: one message ID, one
                // upsert per chunk, each chunk carrying the
                // answer's whole text as it stands, the last
                // chunk complete.
                let reply_id = format!("fake-meta-stream-{}", ctx.sent_counter);
                let chunks = [
                    "Hukum Newton kedua: $F = ma$.",
                    "Hukum Newton kedua: $F = ma$. Untuk pegas: $F = -k\\Delta L$, dan periodenya",
                    "Hukum Newton kedua: $F = ma$. Untuk pegas: $F = -k\\Delta L$, dan periodenya \
                     $T = 2\\pi\\sqrt{m/k}$.",
                ];
                for (i, text) in chunks.iter().enumerate() {
                    let chunk = LiveMessage::text(
                        reply_id.clone(),
                        chat_jid.clone(),
                        Some("Meta AI".to_owned()),
                        *text,
                        ts + 1 + i64::try_from(i).unwrap_or(0),
                        false,
                    );
                    ctx.events.emit(BackendEvent::MessageUpsert(chunk));
                }
            }
            if chat_jid == FAKE_DM_JID {
                // The scripted reply lives under the
                // chat's current timer, like a real
                // incoming ephemeral message would.
                let reply_timer = ctx.chat_state.get(&chat_jid).map_or(0, |c| c.ephemeral_secs);
                let mut reply = LiveMessage::text(
                    format!("fake-reply-{}", ctx.sent_counter),
                    chat_jid,
                    Some("Sarah Miller".to_owned()),
                    "Received!",
                    ts + 1,
                    false,
                );
                if reply_timer > 0 {
                    reply.expires_at = ts + 1 + i64::from(reply_timer);
                }
                ctx.events.emit(BackendEvent::MessageUpsert(reply));
            }

        }
        BackendCommand::SendComment { chat_jid, send_id, parent_id, body, .. } => {
            super::comment::send_comment(
                ctx,
                super::comment::CommentCommand { chat_jid, send_id, parent_id, body },
            );
        }
        BackendCommand::SendInteractiveResponse {
            chat_jid,
            send_id,
            message_id,
            sender_jid: _,
            from_me: _,
            is_list: _,
            flavor: _,
            choice_index: _,
            choice_id: _,
            choice_text,
        } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("interactive_response:{chat_jid}:{choice_text}"));
            }
            let send_id = send_id.unwrap_or_else(|| format!("fake-sent-{}", ctx.sent_counter + 1));
            if take_failure(&mut ctx.fail_next, "SendInteractiveResponse") {
                // The real backend answers a failed send
                // with the structured event, never a
                // worded Error, so the fake does the same.
                ctx.events.emit(BackendEvent::MessageSendFailed {
                    chat_jid: chat_jid.clone(),
                    message_id: send_id.clone(),
                    failure: crate::SendFailure {
                        kind: crate::SendFailureKind::Offline,
                        stage: crate::SendFailureStage::Other,
                    },
                });
            } else {
                ctx.sent_counter += 1;
                let id = send_id;
                let ts = 1_700_000_300 + i64::try_from(ctx.sent_counter).unwrap_or(0);
                let mut echo =
                    LiveMessage::text(id.clone(), chat_jid.clone(), None, choice_text, ts, true);
                // The server's echo of an interactive answer
                // carries the answer's quote of the original,
                // like the wire does: name the original from
                // the scripted roster (its sender, or the
                // chat's title in a DM) over its body.
                let original = scripted_messages()
                    .into_iter()
                    .chain(scripted_group_messages())
                    .find(|m| m.id == message_id && m.chat_jid == chat_jid);
                if let Some(original) = original {
                    echo.quoted_sender = original.sender.clone().or_else(|| {
                        scripted_chats().into_iter().find(|c| c.jid == chat_jid).map(|c| c.title)
                    });
                    echo.quoted_body = Some(original.body.clone());
                }
                ctx.events.emit(BackendEvent::MessageSent {
                    chat_jid: chat_jid.clone(),
                    message_id: id.clone(),
                    echo_id: None,
                });
                ctx.events.emit(BackendEvent::MessageUpsert(echo));
                ctx.events.emit(BackendEvent::Receipt {
                    chat_jid,
                    message_ids: vec![id],
                    kind: crate::ReceiptKind::Delivered,
                    at: ts,
                    actor: None,
                });
            }
        }
        BackendCommand::SetDisappearingTimer { chat_jid, duration_secs } => {
            if take_failure(&mut ctx.fail_next, "SetDisappearingTimer") {
                ctx.events.emit(BackendEvent::DisappearingTimerFailed {
                    chat_jid,
                    message: "Changing disappearing messages failed: connection lost".to_owned(),
                });
            } else {
                if let Some(chat) = ctx.chat_state.get_mut(&chat_jid) {
                    chat.ephemeral_secs = duration_secs;
                    ctx.events.emit(BackendEvent::ChatUpsert(chat.clone()));
                }
                ctx.events.emit(BackendEvent::DisappearingChanged { chat_jid, duration_secs });
            }
        }
        BackendCommand::SendMedia {
            chat_jid,
            send_id,
            kind,
            data,
            caption,
            file_name,
            seconds,
            ephemeral_secs,
            ..
        } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("send_media:{chat_jid}:{kind:?}:{}", data.len()));
            }
            if data.is_empty() {
                ctx.events.emit(BackendEvent::Error {
                    message: "That media file is empty, nothing was sent.".to_owned(),
                });
                return Ok(ArmFlow::Continue);
            }
            ctx.sent_counter += 1;
            let id = send_id.unwrap_or_else(|| format!("fake-media-{}", ctx.sent_counter));
            let ts = 1_700_000_300 + i64::try_from(ctx.sent_counter).unwrap_or(0);
            let label = match kind {
                crate::MediaKind::Photo => "[photo]",
                crate::MediaKind::Video => "[video]",
                crate::MediaKind::Voice => "[voice note]",
                crate::MediaKind::Audio => "[audio]",
                crate::MediaKind::Document => "[document]",
                crate::MediaKind::Sticker => "[sticker]",
            };
            let body = if !caption.is_empty() {
                caption.clone()
            } else if kind == crate::MediaKind::Document {
                file_name.clone().unwrap_or_else(|| label.to_owned())
            } else {
                label.to_owned()
            };
            let mut msg = LiveMessage::text(id.clone(), chat_jid.clone(), None, body, ts, true);
            if ephemeral_secs > 0 {
                msg.expires_at = ts + i64::from(ephemeral_secs);
            }
            msg.kind = crate::LiveMessageKind::Media {
                media: kind,
                caption: if kind == crate::MediaKind::Document {
                    file_name.unwrap_or(caption)
                } else {
                    caption
                },
                seconds,
                size_bytes: data.len() as u64,
            };
            ctx.events.emit(BackendEvent::MessageSent {
                chat_jid: chat_jid.clone(),
                message_id: id.clone(),
                echo_id: None,
            });
            ctx.events.emit(BackendEvent::MessageUpsert(msg));
            ctx.events.emit(BackendEvent::Receipt {
                chat_jid: chat_jid.clone(),
                message_ids: vec![id.clone()],
                kind: crate::ReceiptKind::Delivered,
                at: ts,
                actor: None,
            });
            defer_read_receipt(ctx.events.clone(), chat_jid.clone(), id, ts);
        }
        BackendCommand::SendLocation {
            chat_jid,
            send_id,
            name,
            latitude,
            longitude,
            ephemeral_secs,
        } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("send_location:{chat_jid}:{latitude}:{longitude}"));
            }
            ctx.sent_counter += 1;
            let id = send_id.unwrap_or_else(|| format!("fake-location-{}", ctx.sent_counter));
            let ts = 1_700_000_300 + i64::try_from(ctx.sent_counter).unwrap_or(0);
            let label = if name.is_empty() { "Location".to_owned() } else { name.clone() };
            let mut msg = LiveMessage::text(id.clone(), chat_jid.clone(), None, label, ts, true);
            if ephemeral_secs > 0 {
                msg.expires_at = ts + i64::from(ephemeral_secs);
            }
            msg.kind = crate::LiveMessageKind::Location { name, latitude, longitude };
            ctx.events.emit(BackendEvent::MessageSent {
                chat_jid: chat_jid.clone(),
                message_id: id.clone(),
                echo_id: None,
            });
            ctx.events.emit(BackendEvent::MessageUpsert(msg));
            ctx.events.emit(BackendEvent::Receipt {
                chat_jid: chat_jid.clone(),
                message_ids: vec![id.clone()],
                kind: crate::ReceiptKind::Delivered,
                at: ts,
                actor: None,
            });
            defer_read_receipt(ctx.events.clone(), chat_jid.clone(), id, ts);
        }
        BackendCommand::CreateEvent {
            chat_jid,
            name,
            description,
            start_time,
            end_time,
            location,
            join_link,
            scheduled_call,
            extra_guests,
        } => {
            ctx.sent_counter += 1;
            let mut msg = LiveMessage::text(
                format!("fake-event-sent-{}", ctx.sent_counter),
                chat_jid,
                None,
                name.clone(),
                1_700_000_300 + i64::try_from(ctx.sent_counter).unwrap_or(0),
                true,
            );
            msg.kind = crate::LiveMessageKind::Event {
                name,
                description,
                start_time,
                end_time,
                location,
                join_link,
                scheduled_call,
                extra_guests,
                canceled: false,
                my_rsvp: None,
                going: 0,
                maybe: 0,
                not_going: 0,
            };
            // A created event carries its (placeholder)
            // secret and creator, like the real backend's
            // creation upsert does.
            msg.event_secret = Some(vec![5u8; 32]);
            msg.event_creator = Some(FAKE_OWN_JID.to_owned());
            ctx.events_map.insert(msg.id.clone(), msg.clone());
            ctx.events.emit(BackendEvent::MessageUpsert(msg));
        }
        BackendCommand::RegisterEventSecret { chat_jid, message_id, .. } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("event_secret_registration:{chat_jid}:{message_id}"));
            }
        }
        BackendCommand::RespondEvent { chat_jid, message_id, response, extra_guest_count } => {
            // The contract matches the real backend: an
            // answer is answered by an EventResponse event
            // carrying my new current answer (last-response-
            // wins replace semantics). Tallies are the app's
            // aggregation job; the fake only keeps its own
            // record of my answer so its model of the event
            // stays coherent. An unknown event answers with
            // the honest failure, like the real backend does
            // when an event's secret never reached the device.
            if take_failure(&mut ctx.fail_next, "RespondEvent") {
                ctx.events.emit(BackendEvent::EventRespondFailed {
                    chat_jid,
                    message_id,
                    message: "Answering failed: connection lost".to_owned(),
                });
            } else if let Some(msg) = ctx.events_map.get_mut(&message_id) {
                if let crate::LiveMessageKind::Event { my_rsvp, .. } = &mut msg.kind {
                    *my_rsvp = Some(response);
                }
                ctx.events.emit(BackendEvent::EventResponse {
                    chat_jid,
                    message_id,
                    responder_jid: FAKE_OWN_JID.to_owned(),
                    from_me: true,
                    response,
                    extra_guest_count,
                });
            } else {
                ctx.events.emit(BackendEvent::EventRespondFailed {
                    chat_jid,
                    message_id,
                    message: "Answering failed: that event is not part of this chat.".to_owned(),
                });
            }
        }
        BackendCommand::EditEvent {
            chat_jid,
            message_id,
            name,
            description,
            start_time,
            end_time,
            location,
            join_link,
            scheduled_call,
            extra_guests,
            canceled,
        } => {
            // The contract matches the real backend: a
            // landed edit is answered by an EventEdited
            // event carrying the whole new field set (a
            // cancellation is the same shape with the flag
            // set), and the fake's stored event takes the
            // same fields so its model stays coherent.
            if take_failure(&mut ctx.fail_next, "EditEvent") {
                ctx.events.emit(BackendEvent::EventEditFailed {
                    chat_jid,
                    message_id,
                    message: "Editing the event failed: connection lost".to_owned(),
                });
            } else if let Some(msg) = ctx.events_map.get_mut(&message_id) {
                if let crate::LiveMessageKind::Event {
                    name: n,
                    description: d,
                    start_time: s,
                    end_time: e,
                    location: l,
                    join_link: j,
                    scheduled_call: sc,
                    extra_guests: eg,
                    canceled: c,
                    ..
                } = &mut msg.kind
                {
                    *n = name.clone();
                    *d = description.clone();
                    *s = start_time;
                    *e = end_time;
                    *l = location.clone();
                    *j = join_link.clone();
                    *sc = scheduled_call;
                    *eg = extra_guests;
                    *c = canceled;
                }
                ctx.events.emit(BackendEvent::EventEdited {
                    chat_jid,
                    message_id,
                    name,
                    description,
                    start_time,
                    end_time,
                    location,
                    join_link,
                    scheduled_call,
                    extra_guests,
                    canceled,
                });
            } else {
                ctx.events.emit(BackendEvent::EventEditFailed {
                    chat_jid,
                    message_id,
                    message: "Editing the event failed: that event is not part of this chat."
                        .to_owned(),
                });
            }
        }
        BackendCommand::React { chat_jid, message_id, emoji, .. } => {
            if take_failure(&mut ctx.fail_next, "React") {
                ctx.events.emit(BackendEvent::ReactionFailed {
                    chat_jid,
                    message_id,
                    message: "Reaction failed: connection lost".to_owned(),
                });
            } else {
                ctx.events.emit(BackendEvent::ReactionUpdate {
                    chat_jid,
                    message_id,
                    actor: "Me".to_owned(),
                    emoji,
                });
            }
        }
        BackendCommand::MarkAsRead { chat_jid, message_ids, .. } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("mark_as_read:{chat_jid}:{}", message_ids.len()));
            }
            // The read state syncs back like a real one:
            // the server echo reports the chat read (the
            // *Changed family is the adoption channel for
            // state the server holds; the fake simulates
            // the echo at zero latency, see the contract
            // note on BackendEvent).
            if let Some(chat) = ctx.chat_state.get_mut(&chat_jid) {
                chat.unread = 0;
            }
            ctx.events.emit(BackendEvent::ChatReadChanged {
                chat_jid,
                read: true,
                unread_count: 0,
            });
        }
        BackendCommand::MarkAsPlayed { chat_jid, message_ids, .. } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("mark_as_played:{chat_jid}:{}", message_ids.len()));
            }
            // No event: a played receipt changes no state
            // this client mirrors (the note's own read
            // state rides the MarkAsRead path), exactly
            // like the real backend, whose handler only
            // sends the receipt.
        }
        BackendCommand::SetTyping { chat_jid, typing } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("typing:{chat_jid}:{typing}"));
            }
        }
        BackendCommand::SetRecording { .. } | BackendCommand::SetOwnPresence { .. } => {}
        BackendCommand::SetPresenceSubscription { chat_jid, subscribed } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("presence:{chat_jid}:{subscribed}"));
            }
            // The contract the real backend honors: a
            // subscription is answered with the contact's
            // current presence. Generalized:
            // every scripted DM in the roster answers,
            // not only the one scripted DM: contacts the
            // script marks online answer online, the
            // rest answer with a last-seen stamp. Groups
            // and channels have no presence to report.
            if subscribed {
                let online = chat_jid == FAKE_DM_JID
                    || ctx
                        .chat_state
                        .get(&chat_jid)
                        .is_some_and(|c| c.kind == LiveChatKind::Dm && c.unread == 0);
                let is_dm =
                    ctx.chat_state.get(&chat_jid).is_some_and(|c| c.kind == LiveChatKind::Dm)
                        || chat_jid.ends_with("@s.whatsapp.net")
                        || chat_jid.ends_with("@lid");
                if is_dm {
                    ctx.events.emit(BackendEvent::PresenceReceived {
                        chat_jid,
                        online,
                        last_seen: if online { None } else { Some(1_700_000_000) },
                    });
                }
            }
        }
        BackendCommand::EditMessage { chat_jid, message_id, new_body } => {
            if take_failure(&mut ctx.fail_next, "EditMessage") {
                ctx.events.emit(BackendEvent::EditMessageFailed {
                    chat_jid,
                    message_id,
                    message: "Editing failed: connection lost".to_owned(),
                });
            } else {
                ctx.events.emit(BackendEvent::MessageEdited { chat_jid, message_id, new_body });
            }
        }
        BackendCommand::RevokeMessage { chat_jid, message_id, .. } => {
            if take_failure(&mut ctx.fail_next, "RevokeMessage") {
                ctx.events.emit(BackendEvent::RevokeMessageFailed {
                    chat_jid,
                    message_id,
                    message: "Deleting for everyone failed: connection lost".to_owned(),
                });
            } else {
                ctx.events.emit(BackendEvent::MessageRevoked { chat_jid, message_id });
            }
        }
        BackendCommand::DeleteMessageForMe { chat_jid, message_id, .. } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("delete_for_me:{chat_jid}:{message_id}"));
            }
            if take_failure(&mut ctx.fail_next, "DeleteMessageForMe") {
                ctx.events.emit(BackendEvent::DeleteForMeFailed {
                    chat_jid,
                    message_id,
                    message: "Deleting the message failed: connection lost".to_owned(),
                });
            } else {
                ctx.message_state.remove(&(chat_jid.clone(), message_id.clone()));
                ctx.events.emit(BackendEvent::MessageDeletedForMe {
                    chat_jid,
                    message_id,
                    from_snapshot_replay: false,
                });
            }
        }
        BackendCommand::KeepMessage { chat_jid, message_id, keep, .. } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("keep:{chat_jid}:{message_id}:{keep}"));
            }
            if ctx.message_state.contains_key(&(chat_jid.clone(), message_id.clone())) {
                ctx.events.emit(BackendEvent::MessageKept { chat_jid, message_id, kept: keep });
            } else {
                ctx.events.emit(BackendEvent::KeepFailed {
                    chat_jid,
                    message_id,
                    message: "That message is not part of the test-mode script.".to_owned(),
                });
            }
        }
        BackendCommand::ClearChat { chat_jid, keep_starred } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("clear_chat:{chat_jid}:{keep_starred}"));
            }
            if take_failure(&mut ctx.fail_next, "ClearChat") {
                ctx.events.emit(BackendEvent::ClearChatFailed {
                    chat_jid,
                    message: "Clearing the chat failed: connection lost".to_owned(),
                });
            } else {
                ctx.message_state
                    .retain(|(chat, _), msg| *chat != chat_jid || (keep_starred && msg.starred));
                ctx.events.emit(BackendEvent::ChatCleared {
                    chat_jid,
                    delete_starred: !keep_starred,
                    last_message_timestamp: None,
                    from_snapshot_replay: false,
                });
            }
        }
        BackendCommand::DeleteChat { chat_jid } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("delete_chat:{chat_jid}"));
            }
            if take_failure(&mut ctx.fail_next, "DeleteChat") {
                ctx.events.emit(BackendEvent::DeleteChatFailed {
                    chat_jid,
                    message: "Deleting the chat failed: connection lost".to_owned(),
                });
            } else {
                ctx.chat_state.remove(&chat_jid);
                ctx.message_state.retain(|(chat, _), _| *chat != chat_jid);
                ctx.events.emit(BackendEvent::ChatDeleted { chat_jid, from_snapshot_replay: false });
            }
        }
        BackendCommand::MarkChatUnread { chat_jid } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("mark_unread:{chat_jid}"));
            }
            if take_failure(&mut ctx.fail_next, "MarkChatUnread") {
                ctx.events.emit(BackendEvent::MarkUnreadFailed {
                    chat_jid,
                    message: "Marking the chat as unread failed: connection lost".to_owned(),
                });
            } else if let Some(chat) = ctx.chat_state.get_mut(&chat_jid) {
                chat.unread = chat.unread.max(1);
                let chat = chat.clone();
                ctx.events.emit(BackendEvent::ChatUpsert(chat));
            }
        }
        BackendCommand::MarkChatRead { chat_jid } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("mark_read:{chat_jid}"));
            }
            if take_failure(&mut ctx.fail_next, "MarkChatRead") {
                ctx.events.emit(BackendEvent::MarkReadFailed {
                    chat_jid,
                    message: "Marking the chat as read failed: connection lost".to_owned(),
                });
            } else if let Some(chat) = ctx.chat_state.get_mut(&chat_jid) {
                chat.unread = 0;
                let chat = chat.clone();
                ctx.events.emit(BackendEvent::ChatUpsert(chat));
            }
        }
        BackendCommand::SendContact { chat_jid, send_id, name, phone, ephemeral_secs } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("send_contact:{chat_jid}:{phone}"));
            }
            ctx.sent_counter += 1;
            let id = send_id.unwrap_or_else(|| format!("fake-sent-{}", ctx.sent_counter));
            let ts = 1_700_000_300 + i64::try_from(ctx.sent_counter).unwrap_or(0);
            let mut echo = LiveMessage {
                kind: crate::LiveMessageKind::Contact { name: name.clone(), phone },
                ..LiveMessage::text(id.clone(), chat_jid.clone(), None, name, ts, true)
            };
            if ephemeral_secs > 0 {
                echo.expires_at = ts + i64::from(ephemeral_secs);
            }
            ctx.message_state.insert((chat_jid.clone(), id.clone()), echo.clone());
            ctx.events.emit(BackendEvent::MessageSent {
                chat_jid: chat_jid.clone(),
                message_id: id,
                echo_id: None,
            });
            ctx.events.emit(BackendEvent::MessageUpsert(echo));
        }
        BackendCommand::ReportSpam { chat_jid, message_id, .. } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("report_spam:{chat_jid}:{message_id}"));
            }
            if ctx.message_state.contains_key(&(chat_jid.clone(), message_id.clone())) {
                ctx.events.emit(BackendEvent::SpamReported { chat_jid });
            } else {
                ctx.events.emit(BackendEvent::SpamReportFailed {
                    message: "That message is not part of the test-mode script.".to_owned(),
                });
            }
        }
        BackendCommand::ForwardMessage { from_chat_jid, message_id, to_chat_jid } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("forward:{from_chat_jid}:{message_id}->{to_chat_jid}"));
            }
            let source = ctx
                .message_state
                .get(&(from_chat_jid.clone(), message_id.clone()))
                .cloned()
                .or_else(|| ctx.polls.values().find(|m| m.id == message_id).cloned());
            match source {
                Some(msg) if msg.view_once => ctx.events.emit(BackendEvent::Error {
                    message: "View-once media cannot be forwarded.".to_owned(),
                }),
                Some(mut msg) => {
                    ctx.sent_counter += 1;
                    msg.id = format!("fake-fwd-{}", ctx.sent_counter);
                    msg.chat_jid = to_chat_jid;
                    msg.from_me = true;
                    msg.sender = None;
                    msg.forwarded = true;
                    msg.timestamp = 1_700_000_400 + i64::try_from(ctx.sent_counter).unwrap_or(0);
                    ctx.message_state.insert((msg.chat_jid.clone(), msg.id.clone()), msg.clone());
                    ctx.events.emit(BackendEvent::MessageUpsert(msg));
                }
                None => ctx.events.emit(BackendEvent::Error {
                    message: "That message is not part of the test-mode script.".to_owned(),
                }),
            }
        }
        BackendCommand::StarMessage { chat_jid, message_id, star, .. } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("star:{chat_jid}:{message_id}:{star}"));
            }
            if take_failure(&mut ctx.fail_next, "StarMessage") {
                ctx.events.emit(BackendEvent::StarFailed {
                    chat_jid,
                    message_id,
                    message: "Starring failed: connection lost".to_owned(),
                });
            } else {
                let key = (chat_jid.clone(), message_id.clone());
                let entry = ctx
                    .message_state
                    .get(&key)
                    .cloned()
                    .or_else(|| ctx.polls.values().find(|m| m.id == message_id).cloned());
                if let Some(mut msg) = entry {
                    msg.starred = star;
                    ctx.message_state.insert(key, msg.clone());
                    if matches!(msg.kind, crate::LiveMessageKind::Poll { .. }) {
                        ctx.polls.insert(msg.id.clone(), msg.clone());
                    }
                    ctx.events.emit(BackendEvent::MessageUpsert(msg));
                }
                // The server echo, as app-state sync
                // delivers it from a real session.
                ctx.events.emit(BackendEvent::StarChanged { chat_jid, message_id, starred: star });
            }
        }
        BackendCommand::PinMessage { chat_jid, message_id, pin, .. } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("pin_message:{chat_jid}:{message_id}:{pin}"));
            }
            if take_failure(&mut ctx.fail_next, "PinMessage") {
                ctx.events.emit(BackendEvent::PinFailed {
                    chat_jid,
                    message_id,
                    message: "Pinning failed: connection lost".to_owned(),
                });
            } else {
                let key = (chat_jid.clone(), message_id.clone());
                if let Some(msg) = ctx.message_state.get_mut(&key) {
                    msg.pinned = pin;
                    let msg = msg.clone();
                    ctx.events.emit(BackendEvent::MessageUpsert(msg));
                }
                // The pin protocol echo, as a real
                // session delivers it.
                ctx.events.emit(BackendEvent::MessagePinChanged {
                    chat_jid,
                    message_id,
                    pinned: pin,
                });
            }
        }
        BackendCommand::ChatAction { chat_jid, action } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("chat_action:{chat_jid}:{action:?}"));
            }
            if take_failure(&mut ctx.fail_next, "ChatAction") {
                ctx.events.emit(BackendEvent::ChatActionFailed {
                    chat_jid,
                    action,
                    message: "That chat action failed: connection lost".to_owned(),
                });
            } else if matches!(action, crate::ChatAction::Favorite | crate::ChatAction::Unfavorite)
            {
                // Favorites are a whole-list account record,
                // not a per-chat field: the fake rewrites its
                // list and echoes the complete list back, as
                // the real session's sync does. The chat row
                // itself is upserted unchanged.
                crate::favorites::rewrite_in_place(&mut ctx.favorites_state, &chat_jid, action);
                if let Some(chat) = ctx.chat_state.get(&chat_jid) {
                    let chat = chat.clone();
                    ctx.events.emit(BackendEvent::ChatUpsert(chat));
                }
                ctx.events
                    .emit(BackendEvent::FavoritesSync { chat_jids: ctx.favorites_state.clone() });
            } else if let Some(chat) = ctx.chat_state.get_mut(&chat_jid) {
                match action {
                    crate::ChatAction::Archive => chat.archived = true,
                    crate::ChatAction::Unarchive => chat.archived = false,
                    crate::ChatAction::Pin => chat.pinned = true,
                    crate::ChatAction::Unpin => chat.pinned = false,
                    crate::ChatAction::Mute => {
                        chat.muted = true;
                        chat.mute_until = 0;
                    }
                    crate::ChatAction::MuteUntil(until_ms) => {
                        chat.muted = true;
                        chat.mute_until = until_ms / 1000;
                    }
                    crate::ChatAction::Unmute => {
                        chat.muted = false;
                        chat.mute_until = 0;
                    }
                    crate::ChatAction::Lock => chat.locked = true,
                    crate::ChatAction::Unlock => chat.locked = false,
                    // Favorites never reach this match: the
                    // whole-list branch above settles them.
                    crate::ChatAction::Favorite | crate::ChatAction::Unfavorite => {}
                }
                let chat = chat.clone();
                ctx.events.emit(BackendEvent::ChatUpsert(chat.clone()));
                // The server echoes, as app-state sync
                // delivers them from a real session: the
                // archive and mute states are *Changed
                // events there, and the pin state rides
                // PinChanged.
                match action {
                    crate::ChatAction::Archive | crate::ChatAction::Unarchive => {
                        ctx.events.emit(BackendEvent::ArchiveChanged {
                            chat_jid: chat.jid.clone(),
                            archived: chat.archived,
                        });
                    }
                    crate::ChatAction::Pin | crate::ChatAction::Unpin => {
                        ctx.events.emit(BackendEvent::PinChanged {
                            chat_jid: chat.jid.clone(),
                            pinned: chat.pinned,
                        });
                    }
                    crate::ChatAction::Mute
                    | crate::ChatAction::MuteUntil(_)
                    | crate::ChatAction::Unmute => {
                        ctx.events.emit(BackendEvent::MuteChanged {
                            chat_jid: chat.jid.clone(),
                            muted: chat.muted,
                            mute_until: chat.mute_until,
                        });
                    }
                    crate::ChatAction::Lock | crate::ChatAction::Unlock => {
                        ctx.events.emit(BackendEvent::LockChanged {
                            chat_jid: chat.jid.clone(),
                            locked: chat.locked,
                        });
                    }
                    // Favorites echo as the whole list, in
                    // the branch above, not as a Changed event.
                    crate::ChatAction::Favorite | crate::ChatAction::Unfavorite => {}
                }
            }
        }
        BackendCommand::BlockContact { chat_jid, block } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("block:{chat_jid}:{block}"));
            }
            if take_failure(&mut ctx.fail_next, "BlockContact") {
                ctx.events.emit(BackendEvent::BlockFailed {
                    chat_jid,
                    message: "Blocking failed: connection lost".to_owned(),
                });
            } else {
                if block {
                    ctx.blocked_state.insert(chat_jid);
                } else {
                    ctx.blocked_state.remove(&chat_jid);
                }
                let mut list: Vec<String> = ctx.blocked_state.iter().cloned().collect();
                list.sort();
                ctx.events.emit(BackendEvent::Blocklist(list));
            }
        }
        BackendCommand::SetDefaultDisappearingTimer { duration_secs } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("default_disappearing:{duration_secs}"));
            }
            // The real backend hears its own change back
            // as the account sync notification; the fake
            // answers with the same event so the app's
            // adoption path runs in demo mode too.
            ctx.events.emit(BackendEvent::DefaultDisappearingTimerChanged { duration_secs });
        }
        BackendCommand::DownloadMedia { chat_jid, message_id, .. } => {
            handle_download(ctx, chat_jid, message_id);
        }
        // In the demo script the media fetches serve
        // fixture bytes, the way the sticker
        // fetch already did: media QA (fetch state,
        // decode, display, playback) can be rehearsed
        // without a live account. The waiting fake
        // keeps the honest per-message failures. The
        // video fixture is a real generated MP4 (see
        // FIXTURE_MP4), so playback rehearses end to
        // end: a regular video lands in the video
        // cache as VideoReady, a view-once one answers
        // with its bytes, exactly the real backend's
        // two shapes.
        BackendCommand::FetchPhoto { chat_jid, message_id, .. } => {
            if ctx.demo_script {
                let bytes = fixture_png(&message_id);
                ctx.events.emit(BackendEvent::PhotoBytes { chat_jid, message_id, bytes });
            } else {
                ctx.events.emit(BackendEvent::PhotoFetchFailed {
                    chat_jid,
                    message_id,
                    message: "That media is not available in the demo.".to_owned(),
                });
            }
        }
        BackendCommand::FetchVoice { chat_jid, message_id, .. } => {
            if ctx.demo_script {
                ctx.events.emit(BackendEvent::VoiceBytes {
                    chat_jid,
                    message_id,
                    bytes: FIXTURE_VOICE_OPUS.to_vec(),
                });
            } else {
                ctx.events.emit(BackendEvent::VoiceFetchFailed {
                    chat_jid,
                    message_id,
                    message: "That media is not available in the demo.".to_owned(),
                });
            }
        }
        BackendCommand::FetchVideo { chat_jid, message_id, .. } => {
            if !ctx.demo_script {
                ctx.events.emit(BackendEvent::VideoFetchFailed {
                    chat_jid,
                    message_id,
                    message: "That media is not available in the demo.".to_owned(),
                });
            } else if ctx
                .message_state
                .get(&(chat_jid.clone(), message_id.clone()))
                .is_some_and(|m| m.view_once)
            {
                ctx.events.emit(BackendEvent::VideoBytes {
                    chat_jid,
                    message_id,
                    bytes: FIXTURE_MP4.to_vec(),
                });
            } else {
                let dir = ctx.config.data_dir.join("video-cache");
                let stem = crate::downloaded_media_stem(&chat_jid, &message_id);
                let path = dir.join(format!("{stem}.mp4"));
                let saved =
                    std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&path, FIXTURE_MP4));
                match saved {
                    Ok(()) => ctx.events.emit(BackendEvent::VideoReady {
                        chat_jid,
                        message_id,
                        path: path.to_string_lossy().into_owned(),
                    }),
                    Err(_) => ctx.events.emit(BackendEvent::VideoFetchFailed {
                        chat_jid,
                        message_id,
                        message: "That media is not available in the demo.".to_owned(),
                    }),
                }
            }
        }
        BackendCommand::FetchVideoPoster { chat_jid, message_id, .. } => {
            if ctx.demo_script {
                let bytes = fixture_png(&message_id);
                ctx.events.emit(BackendEvent::VideoPosterBytes { chat_jid, message_id, bytes });
            } else {
                ctx.events.emit(BackendEvent::VideoPosterFetchFailed {
                    chat_jid,
                    message_id,
                    message: "That media is not available in the demo.".to_owned(),
                });
            }
        }
        BackendCommand::FetchSticker { chat_jid, message_id, .. } => {
            if ctx.demo_script {
                let bytes = fixture_png(&message_id);
                ctx.events.emit(BackendEvent::StickerBytes { chat_jid, message_id, bytes });
            } else {
                ctx.events.emit(BackendEvent::StickerFetchFailed { chat_jid, message_id });
            }
        }
        BackendCommand::FetchStickerByRef { filehash, .. } => {
            if ctx.demo_script {
                let bytes = fixture_png(&filehash);
                ctx.events.emit(BackendEvent::StickerRefBytes { filehash, bytes });
            } else {
                ctx.events.emit(BackendEvent::StickerRefFetchFailed { filehash });
            }
        }
        BackendCommand::FetchOlderMessages { chat_jid, oldest_message_id, .. } => {
            if let Some(log) = &ctx.command_log {
                log.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(format!("fetch_older:{chat_jid}:{oldest_message_id}"));
            }
            if take_failure(&mut ctx.fail_next, "FetchOlderMessages") {
                ctx.events.emit(BackendEvent::HistoryFetchFailed {
                    chat_jid,
                    message: "Loading older messages failed: connection lost".to_owned(),
                });
                return Ok(ArmFlow::Continue);
            }
            // The answer takes a phone round trip even
            // in test mode: a short delay on a side
            // thread, so the app's loading state is a
            // real state and not a one-frame flash. The
            // page's messages land as ordinary upserts,
            // then the completion event, exactly the
            // real backend's order.
            let (page, end) = older_page(&chat_jid, &oldest_message_id);
            let tick_events = ctx.events.clone();
            let alive = ctx.call_alive.clone();
            let page_delay = ctx.history_page_delay;
            std::thread::Builder::new()
                .name("whatsheaven-fake-history-page".to_owned())
                .spawn(move || {
                    std::thread::sleep(page_delay);
                    if !alive.load(std::sync::atomic::Ordering::Relaxed) {
                        return;
                    }
                    let added = u32::try_from(page.len()).unwrap_or(0);
                    for msg in page {
                        tick_events.emit(BackendEvent::MessageUpsert(msg));
                    }
                    tick_events.emit(BackendEvent::HistoryPageFetched {
                        chat_jid,
                        added,
                        end_of_history: end,
                    });
                })
                .ok();
        }
        _ => return Err(cmd),
    }
    Ok(ArmFlow::Done)
}
