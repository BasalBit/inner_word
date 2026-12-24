//! Theme tokens and shared GPUI widgets for Inner Word.
//!
//! # Setup
//!
//! ```ignore
//! Application::new()
//!     .with_assets(innerword_ui::assets::Assets)      // icons (see `assets` to chain your own)
//!     .run(|cx| {
//!         innerword_ui::theme::init(ThemeMode::System, cx);
//!         // app-wide bindings first, then the widget bindings, so that a
//!         // widget binding wins over a context-free app binding for the same key
//!         innerword_ui::init(cx);
//!     });
//! ```
//!
//! # Widgets
//!
//! | Module | What |
//! |---|---|
//! | [`text_field`] | [`TextField`]: single-line input with IME, selection, clipboard, undo |
//! | [`picker`] | [`Picker`]: query field + filtered virtual list, driven by a [`PickerDelegate`] |
//! | [`fuzzy`] | Fuzzy subsequence matcher with match positions |
//! | [`modal`] | [`ModalLayer`]: one modal at a time, backdrop, focus restore |
//! | [`context_menu`] | [`ContextMenu`]: right-click and drop-down menus, drawn by the toast layer (nothing to mount) |
//! | [`key_hint`] | [`KeyHint`]: key bindings as macOS glyphs, looked up from the keymap |
//! | [`keymap`] | asking the keymap what a key does, for code that sees a key before the bindings do |
//! | [`icon`] | [`Icon`] / [`IconName`]: embedded 16px line icons |
//! | [`button`] | [`Button`]: primary / subtle / danger, focusable |
//! | [`toggle`] | [`Switch`] and [`Checkbox`] rows |
//! | [`segmented`] | [`SegmentedControl`] |
//! | [`label`] | [`SectionLabel`], [`Divider`], [`HighlightedLabel`] |
//! | [`confirm`] | [`ConfirmDialog`] |
//! | [`toast`] | [`ToastLayer`] / [`Toast`] |
//! | [`tooltip`] | [`Tooltip`]: the name of a control and its key, on hover |
//! | [`focus`] | tab navigation helper |
//! | [`command`] | [`CommandDescriptor`]: how crates publish commands to the palette and shortcuts overlay |

pub mod assets;
pub mod button;
pub mod command;
pub mod confirm;
pub mod context_menu;
pub mod focus;
pub mod fuzzy;
pub mod icon;
pub mod key_hint;
pub mod keymap;
pub mod label;
pub mod modal;
pub mod picker;
pub mod segmented;
pub mod text_field;
pub mod theme;
pub mod toast;
pub mod toggle;
pub mod tooltip;

pub use button::{Button, ButtonSize, ButtonVariant};
pub use command::CommandDescriptor;
pub use confirm::{ConfirmDialog, ConfirmDialogEvent};
pub use context_menu::{ContextMenu, ContextMenuItem, ContextMenuLayer, MenuAnchor};
pub use icon::{Icon, IconName};
pub use key_hint::{KeyHint, KeyLabel};
pub use label::{Divider, HighlightedLabel, SectionLabel};
pub use modal::{DismissedByUser, ModalLayer, ModalPlacement};
pub use picker::{Picker, PickerDelegate, PickerEntry, PickerItem};
pub use segmented::SegmentedControl;
pub use text_field::{FieldAppearance, TextField, TextFieldEvent};
pub use theme::{ActiveTheme, Theme, ThemeColors, ThemeMode};
pub use toast::{Toast, ToastKind, ToastLayer};
pub use toggle::{Checkbox, Switch};
pub use tooltip::Tooltip;

/// Installs the key bindings of every widget in this crate. Call once at
/// startup, after [`theme::init`] and after the app's own context-free
/// bindings (bindings without a context tie with the deepest context and
/// the later one wins).
pub fn init(cx: &mut gpui::App) {
    // First, so that an open menu sees a key before any other interceptor.
    context_menu::init(cx);
    cx.bind_keys(text_field::key_bindings());
    cx.bind_keys(picker::key_bindings());
    cx.bind_keys(modal::key_bindings());
    cx.bind_keys(button::key_bindings());
    cx.bind_keys(toggle::key_bindings());
    cx.bind_keys(segmented::key_bindings());
    cx.bind_keys(confirm::key_bindings());
    cx.bind_keys(focus::key_bindings());
}
