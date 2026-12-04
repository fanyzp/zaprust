//! The passkey gate's connect-card content (SHORTCAKE_PASSKEY):
//! the assertion stage's ceremony chooser, progress and PIN
//! prompt, and the verification stage's code tiles. Free
//! functions over the app state, per the module fences; the
//! gate's session plumbing lives in
//! `crate::live::session::passkey_link`.

use crate::connect::{FIELD_W, QR_SLOT};
use crate::state::App;
use crate::theme::{rgb, SP_1_5, SP_2, SP_3};
use core::theme::Tokens;
use eframe::egui::{self, RichText, Sense, Vec2};

/// The passkey gate's card content: the server interrupted
/// this link with a passkey check (SHORTCAKE_PASSKEY). At
/// the assertion stage the in-app ceremony
/// (`crate::passkey`) produces the assertion: the user
/// picks the authenticator, the ceremony's progress and
/// its PIN prompt render here. At the verification stage
/// the code is shown in the house code tiles and the
/// Confirm button sends the confirmation the flow waits
/// for.
pub(crate) fn connect_passkey_panel(
    app: &mut App,
    ui: &mut egui::Ui,
    t: Tokens,
    stage: &crate::passkey::PasskeyStage,
) {
    ui.add_space(SP_1_5);
    ui.label(RichText::new(crate::i18n::t("connect.passkey_title")).size(15.0).strong());
    ui.add_space(SP_3);
    match stage {
        crate::passkey::PasskeyStage::AwaitingAssertion { .. } => {
            connect_passkey_assertion(app, ui, t);
        }
        crate::passkey::PasskeyStage::AwaitingConfirmation { code } => {
            ui.label(
                RichText::new(crate::i18n::t("connect.passkey_confirm_body"))
                    .size(12.0)
                    .color(rgb(t.text_secondary)),
            );
            ui.add_space(SP_3);
            // The library's code carries a display dash;
            // the tiles take the eight characters only.
            let display: String = code.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
            crate::connect::draw_pair_code_tiles(
                ui,
                t,
                crate::connect::pair_code_tiles(Some(&display)),
            );
            ui.add_space(SP_2);
            if crate::widgets::button(
                ui,
                t,
                &crate::i18n::t("connect.passkey_confirm_button"),
                crate::widgets::Btn::Primary,
            )
            .clicked()
            {
                crate::live::confirm_passkey_link(app);
            }
        }
    }
}

/// The assertion stage of the passkey gate: a chooser
/// until a ceremony starts, the running ceremony's state
/// while it runs, and a plain waiting line once an
/// assertion has been submitted. A pending PIN prompt
/// takes over the whole stage.
fn connect_passkey_assertion(app: &mut App, ui: &mut egui::Ui, t: Tokens) {
    // Snapshot first: the actions below borrow self again.
    let (phase, prompt, submitted) = match &app.session.live {
        Some(session) => (
            session.passkey_ceremony.phase,
            session.passkey_ceremony.pin_prompt.as_ref().map(|pending| pending.prompt.clone()),
            session.passkey_ceremony.submitted,
        ),
        None => (None, None, false),
    };
    if let Some(prompt) = prompt {
        connect_passkey_pin(app, ui, t, &prompt);
        return;
    }
    if submitted {
        ui.label(
            RichText::new(crate::i18n::t("connect.passkey_verifying"))
                .size(12.0)
                .color(rgb(t.text_secondary)),
        );
        return;
    }
    let Some(phase) = phase else {
        ui.label(
            RichText::new(crate::i18n::t("connect.passkey_waiting_body"))
                .size(12.0)
                .color(rgb(t.text_secondary)),
        );
        ui.add_space(SP_3);
        if crate::widgets::button(
            ui,
            t,
            &crate::i18n::t("connect.passkey_use_key"),
            crate::widgets::Btn::Primary,
        )
        .clicked()
        {
            crate::live::start_passkey_ceremony(
                app,
                crate::passkey::PasskeyTransport::SecurityKey,
                ui.ctx(),
            );
        }
        ui.add_space(SP_2);
        if crate::widgets::button(
            ui,
            t,
            &crate::i18n::t("connect.passkey_use_phone"),
            crate::widgets::Btn::Secondary,
        )
        .clicked()
        {
            crate::live::start_passkey_ceremony(
                app,
                crate::passkey::PasskeyTransport::Phone,
                ui.ctx(),
            );
        }
        return;
    };
    connect_passkey_phase_line(app, ui, t, phase);
}

/// The ceremony's PIN prompt: a password field bound to
/// the ceremony slot's draft (wiped when the prompt is
/// answered, never stored anywhere else), a Continue that
/// hands the typed PIN to the waiting authenticator, and
/// a Cancel that ends the check as a cancellation.
fn connect_passkey_pin(
    app: &mut App,
    ui: &mut egui::Ui,
    t: Tokens,
    prompt: &crate::passkey::PinPrompt,
) {
    ui.label(
        RichText::new(crate::i18n::t(if prompt.set_new {
            "connect.passkey_pin_set_title"
        } else {
            "connect.passkey_pin_title"
        }))
        .size(13.0)
        .strong(),
    );
    ui.add_space(SP_2);
    ui.label(
        RichText::new(crate::i18n::t(if prompt.set_new {
            "connect.passkey_pin_set_body"
        } else {
            "connect.passkey_pin_body"
        }))
        .size(12.0)
        .color(rgb(t.text_secondary)),
    );
    if let Some(left) = prompt.attempts_left {
        ui.add_space(SP_1_5);
        ui.label(
            RichText::new(crate::i18n::tf(
                "connect.passkey_pin_attempts",
                "count",
                &left.to_string(),
            ))
            .size(11.0)
            .color(rgb(t.text_faint)),
        );
    }
    ui.add_space(SP_3);
    if let Some(session) = &mut app.session.live {
        ui.add(
            egui::TextEdit::singleline(&mut session.passkey_ceremony.pin_draft)
                .password(true)
                .desired_width(FIELD_W),
        );
    }
    ui.add_space(SP_3);
    ui.horizontal(|ui| {
        if crate::widgets::button(
            ui,
            t,
            &crate::i18n::t("connect.passkey_pin_continue"),
            crate::widgets::Btn::Primary,
        )
        .clicked()
        {
            let draft = app
                .session
                .live
                .as_ref()
                .map(|s| s.passkey_ceremony.pin_draft.clone())
                .unwrap_or_default();
            crate::live::answer_passkey_pin(app, Some(draft));
        }
        if crate::widgets::button(
            ui,
            t,
            &crate::i18n::t("connect.passkey_pin_cancel"),
            crate::widgets::Btn::Secondary,
        )
        .clicked()
        {
            crate::live::answer_passkey_pin(app, None);
        }
    });
}

/// The running ceremony's progress line (and, for the phone
/// transport, its QR code) for one ceremony phase.
fn connect_passkey_phase_line(
    app: &App,
    ui: &mut egui::Ui,
    t: Tokens,
    phase: crate::passkey::CeremonyPhase,
) {
    use crate::passkey::CeremonyPhase;
    let line = |ui: &mut egui::Ui, key: &str| {
        ui.label(RichText::new(crate::i18n::t(key)).size(12.0).color(rgb(t.text_secondary)));
    };
    match phase {
        CeremonyPhase::Starting | CeremonyPhase::SearchingKey => {
            line(ui, "connect.passkey_searching");
        }
        CeremonyPhase::TouchKey => line(ui, "connect.passkey_touch_key"),
        CeremonyPhase::PhoneQr => {
            if let Some(matrix) =
                app.session.live.as_ref().and_then(|s| s.passkey_ceremony.hybrid_qr.clone())
            {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(QR_SLOT), Sense::hover());
                crate::connect::draw_qr_matrix(ui.painter(), rect, &matrix);
                ui.add_space(SP_3);
            }
            line(ui, "connect.passkey_phone_scan");
        }
        CeremonyPhase::PhoneConnecting => line(ui, "connect.passkey_phone_connecting"),
        CeremonyPhase::PhoneConnected => line(ui, "connect.passkey_phone_connected"),
        CeremonyPhase::PhoneAuthenticating => {
            line(ui, "connect.passkey_phone_authenticating");
        }
        CeremonyPhase::UvRetry { attempts_left } => {
            line(ui, "connect.passkey_uv_retry");
            if let Some(left) = attempts_left {
                ui.add_space(SP_1_5);
                ui.label(
                    RichText::new(crate::i18n::tf(
                        "connect.passkey_pin_attempts",
                        "count",
                        &left.to_string(),
                    ))
                    .size(11.0)
                    .color(rgb(t.text_faint)),
                );
            }
        }
    }
}
