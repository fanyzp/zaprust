//! App-side facade for the widget library, which lives in the
//! `ui-kit` crate (modularization step 4). Re-exported so the
//! app's existing `crate::widgets::*` paths keep resolving; new
//! code should still enter through here rather than depending on
//! ui-kit paths directly.

pub(crate) use ui_kit::widgets::*;
