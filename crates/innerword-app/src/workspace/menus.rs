//! The app's own context menus, and what the app adds to the menus of the
//! other crates.
//!
//! Everything the keyboard can do is also on a menu for the mouse:
//!
//! | Where | How it opens | What it offers |
//! |---|---|---|
//! | The title above the text | right-click, or a click on the chevron beside it | rename, export, print, version history, document settings, reveal in the library, and the assistant's side chat while the assistant is shown |
//! | The small sparkle at the right of the status bar (only while the assistant is shown) | click | shows or hides the assistant's side chat |
//! | "Saved" in the status bar | click or right-click | save now, version history |
//! | The counts in the status bar | click or right-click | which counts are shown, the character limit |
//! | The page indicator | click turns page view off; right-click | page view, orientation, document settings |
//! | The character-limit indicator | click or right-click | the network to count against, off |
//! | The zoom ("125 %") | click or right-click | zoom in and out, actual size, fit width, fit page, life size, the steps (`zoom.rs`) |
//! | "Table, row 2 of 5" (only while the caret is in a table) | click or right-click | the commands of Format > Table, Header Row and the column's alignment checked (`tables.rs`) |
//! | "Page 132 of 400 · 33 %" (an open book) | click or right-click | back, go to page, furthest read, mark as finished (`book.rs`) |
//! | The Vim mode chip | click or right-click (the Vim crate's own menu) | plus "Settings…" from here |
//! | The text | right-click or `ctrl-enter` (the editor tools' menu) | plus "Add Comment" and "Go to Comment" from here, and "Ask the Assistant" while the assistant is shown |
//! | A word marked as misspelled | the same menu | led by the suggestions, "Learn Spelling" and "Ignore Spelling" (the spell checker's rows, put first from here) |
//! | A selection made with the mouse | by itself (the editor tools' format bar) | plus an "Add Comment" button from here, and "Ask the Assistant" while the assistant is shown |
//! | A row of the library | right-click, `ctrl-enter` or its "more" button (the panel's menu) | plus "Export…" and "Version History…" from here |
//!
//! The menus are [`innerword_ui::ContextMenu`]s. An item that is a command is
//! the command's action: the menu shows its key and choosing it does what
//! the key does. A menu never takes the keyboard.

use std::{cell::Cell, rc::Rc};

use gpui::{Bounds, Context, IntoElement, Pixels, Styled as _, Window, canvas};
use innerword_comments as comments;
use innerword_editor_tools::FormatBarButton;
use innerword_export::SocialNetwork;
use innerword_library::{DocumentId, LibraryItem, LibraryMenuTarget};
use innerword_ui::{ContextMenu, ContextMenuItem, IconName, MenuAnchor, Toast};

use super::{SidePanel, Workspace};
use crate::{
    actions::*,
    export::ExportTarget,
    settings::{character_limit_name, keys},
    settings_view::SettingRow,
    welcome,
};

/// What the text menu and the format bar call the quick chat.
pub const ASK_THE_ASSISTANT: &str = "Ask the Assistant";

/// The menus of the workspace itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MenuKind {
    /// The open document: on its title above the text.
    Title,
    /// Saving: on the save state in the status bar.
    Save,
    /// What the status bar counts: on the word, character and reading
    /// time counts.
    Statistics,
    /// Page view: on the page indicator of the status bar.
    Page,
    /// The character limit: on its indicator in the status bar.
    Limit,
    /// The zoom of the text: on its percentage in the status bar.
    Zoom,
    /// The caret's table: on the item "Table" of the status bar, while the
    /// caret is in a table.
    Table,
    /// Where the reader of the open book is: on its place in the status bar.
    Book,
}

impl MenuKind {
    /// Every menu of the workspace.
    pub const ALL: [MenuKind; 8] = [
        MenuKind::Title,
        MenuKind::Save,
        MenuKind::Statistics,
        MenuKind::Page,
        MenuKind::Limit,
        MenuKind::Zoom,
        MenuKind::Table,
        MenuKind::Book,
    ];

    /// The name of the menu in scripted runs (`menu:title`).
    pub fn name(self) -> &'static str {
        match self {
            MenuKind::Title => "title",
            MenuKind::Save => "save",
            MenuKind::Statistics => "statistics",
            MenuKind::Page => "page",
            MenuKind::Limit => "limit",
            MenuKind::Zoom => "zoom",
            MenuKind::Table => "table",
            MenuKind::Book => "book",
        }
    }

    /// The menu called `name` in a scripted run.
    pub fn parse(name: &str) -> Option<MenuKind> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }

    /// The debug selector of the control the menu belongs to (tests click
    /// it).
    pub fn selector(self) -> &'static str {
        match self {
            MenuKind::Title => "title-menu",
            MenuKind::Save => "status-save",
            MenuKind::Statistics => "status-statistics",
            MenuKind::Page => "status-page",
            MenuKind::Limit => "status-limit",
            MenuKind::Zoom => "status-zoom",
            MenuKind::Table => "status-table",
            MenuKind::Book => "status-book",
        }
    }

    fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|kind| *kind == self)
            .unwrap_or_default()
    }
}

/// Where the controls that have a menu were drawn in the last frame. A
/// menu opened from the keyboard, from a script or by a plain click drops
/// down from (or rises above) its control.
#[derive(Clone, Default)]
pub struct Anchors(Rc<[Cell<Option<Bounds<Pixels>>>; 8]>);

impl Anchors {
    /// Where the control of `kind` was drawn, if it was.
    pub fn get(&self, kind: MenuKind) -> Option<Bounds<Pixels>> {
        self.0[kind.index()].get()
    }

    /// Forgets every position (before a frame is built: a control that is
    /// not drawn in it has no place).
    pub(crate) fn clear(&self) {
        for cell in self.0.iter() {
            cell.set(None);
        }
    }

    /// An element that fills its (relatively positioned) parent and notes
    /// where that is, as the place of the control of `kind`. It takes no
    /// part in hit testing.
    pub(crate) fn track(&self, kind: MenuKind) -> impl IntoElement + use<> {
        let anchors = self.clone();
        canvas(
            move |bounds, _, _| anchors.0[kind.index()].set(Some(bounds)),
            |_, _, _, _| {},
        )
        .absolute()
        .size_full()
    }
}

/// "Import Book…" of a menu of the library, into `folder`.
fn import_book_item(
    workspace: &gpui::WeakEntity<Workspace>,
    folder: Option<innerword_library::FolderId>,
) -> ContextMenuItem {
    let workspace = workspace.clone();
    ContextMenuItem::new("Import Book…", move |window, cx| {
        workspace
            .update(cx, |this, cx| {
                this.choose_books_to_import(folder, window, cx)
            })
            .ok();
    })
}

/// What the app adds to the menu of book `id`'s row in the library.
fn book_row_items(
    workspace: &gpui::WeakEntity<Workspace>,
    id: DocumentId,
    cx: &gpui::App,
) -> Vec<ContextMenuItem> {
    let finished = workspace.upgrade().is_some_and(|this| {
        let library = this.read(cx).library.read(cx);
        library
            .book_progress(id)
            .is_some_and(|progress| progress.finished)
    });
    let item =
        |label: &'static str,
         act: fn(&mut Workspace, DocumentId, &mut Window, &mut Context<Workspace>)| {
            let workspace = workspace.clone();
            ContextMenuItem::new(label, move |window, cx| {
                workspace
                    .update(cx, |this, cx| act(this, id, window, cx))
                    .ok();
            })
        };
    vec![
        item(
            if finished {
                "Mark as Not Finished"
            } else {
                "Mark as Finished"
            },
            |this, id, _, cx| this.toggle_book_finished(id, cx),
        ),
        item("Export Notes…", |this, id, window, cx| {
            this.export_book_notes(id, window, cx)
        }),
        item("Export Book File…", |this, id, window, cx| {
            this.export_book_file(id, window, cx)
        }),
    ]
}

impl Workspace {
    /// The items of the workspace menu `kind` as things are now. Empty
    /// when the menu has nothing to act on (no document is open).
    pub fn menu_items(&self, kind: MenuKind, cx: &mut Context<Self>) -> Vec<ContextMenuItem> {
        if self.open_board_id().is_some() {
            return self.board_menu_items(kind, cx);
        }
        if self.open_book_id().is_some() {
            return self.book_menu_items_of(kind, cx);
        }
        if self.page.is_some() {
            return self.page_menu_items(kind, cx);
        }
        if self.session.is_none() {
            return Vec::new();
        }
        let weak = cx.weak_entity();
        match kind {
            MenuKind::Title => {
                let mut items = vec![
                    ContextMenuItem::action("Rename…", RenameDocument),
                    ContextMenuItem::action("Export…", Export),
                    ContextMenuItem::action("Export as PDF…", ExportPdf),
                ];
                // Only where print jobs have somewhere to go: without
                // that the command has no handler.
                if self.can_print(cx) {
                    items.push(ContextMenuItem::action("Print…", Print));
                }
                items.extend([
                    ContextMenuItem::action("Version History…", ShowVersionHistory),
                    ContextMenuItem::action("Document Settings…", OpenDocumentSettings),
                    ContextMenuItem::separator(),
                    ContextMenuItem::action("Reveal in Library", RevealInLibrary),
                ]);
                // The side chat is about this document: it opens from here
                // too, while the assistant is shown.
                if self.assistant_shown() {
                    items.push(ContextMenuItem::separator());
                    items.push(
                        ContextMenuItem::action("Assistant", ToggleAssistant).checked(
                            self.right_panel_shown() == Some(super::RightPanel::Assistant),
                        ),
                    );
                }
                items
            }
            MenuKind::Save => vec![
                ContextMenuItem::action("Save Now", SaveNow),
                ContextMenuItem::action("Version History…", ShowVersionHistory),
            ],
            MenuKind::Statistics => {
                let shown = |label: &'static str, key: &'static str, on: bool| {
                    let weak = weak.clone();
                    ContextMenuItem::new(label, move |_, cx| {
                        weak.update(cx, |this, cx| this.write_setting(key, &!on, cx))
                            .ok();
                    })
                    .checked(on)
                };
                vec![
                    ContextMenuItem::section("Shown in the status bar"),
                    shown("Word Count", keys::STATUS_WORDS, self.settings.status_words),
                    shown(
                        "Character Count",
                        keys::STATUS_CHARACTERS,
                        self.settings.status_characters,
                    ),
                    shown(
                        "Reading Time",
                        keys::STATUS_READING_TIME,
                        self.settings.status_reading_time,
                    ),
                    ContextMenuItem::separator(),
                    ContextMenuItem::submenu("Character Limit", self.limit_items(cx)),
                ]
            }
            MenuKind::Page => {
                let page_view = self.editor.read(cx).page_view();
                vec![
                    ContextMenuItem::action("Page View", TogglePageView).checked(page_view),
                    ContextMenuItem::action("Switch Portrait and Landscape", TogglePageOrientation),
                    ContextMenuItem::separator(),
                    ContextMenuItem::action("Document Settings…", OpenDocumentSettings),
                ]
            }
            MenuKind::Zoom => self.zoom_menu_items(cx),
            MenuKind::Table => self.table_menu_items(cx),
            MenuKind::Book => Vec::new(),
            MenuKind::Limit => {
                let mut items = vec![ContextMenuItem::section("Count the text against")];
                items.extend(self.limit_items(cx));
                items.push(ContextMenuItem::separator());
                items.push(ContextMenuItem::new("Settings…", move |window, cx| {
                    weak.update(cx, |this, cx| {
                        this.show_settings(Some(SettingRow::CharacterLimit), window, cx)
                    })
                    .ok();
                }));
                items
            }
        }
    }

    /// The menus of the title and the status bar items while a page is
    /// open: the title's has what can be done with a page, the zoom's the
    /// page's zoom; the others have nothing to act on.
    fn page_menu_items(&self, kind: MenuKind, cx: &mut Context<Self>) -> Vec<ContextMenuItem> {
        use crate::actions::{CopyPageAddress, OpenPageAddress, ReloadPage};
        let has_source = self
            .page
            .as_ref()
            .and_then(super::page::PageSession::page_item)
            .is_some_and(|page| page.source_url.is_some());
        match kind {
            MenuKind::Title => {
                let mut items = vec![
                    ContextMenuItem::action("Rename…", RenameDocument),
                    ContextMenuItem::action("Reload Page", ReloadPage),
                    ContextMenuItem::action("Find in Page…", innerword_editor_tools::actions::Find),
                ];
                if has_source {
                    items.push(ContextMenuItem::action(
                        "Copy Page Address",
                        CopyPageAddress,
                    ));
                    items.push(ContextMenuItem::action(
                        "Open Page Address in Browser",
                        OpenPageAddress,
                    ));
                }
                items.push(ContextMenuItem::separator());
                if self.can_print(cx) {
                    items.push(ContextMenuItem::action("Print…", Print));
                }
                items.push(ContextMenuItem::action("Export…", Export));
                // WebKit's print into a file: only where pages are shown.
                if self.can_export_pdf(cx) {
                    items.push(ContextMenuItem::action("Export as PDF…", ExportPdf));
                }
                items.extend([
                    ContextMenuItem::action("Version History…", ShowVersionHistory),
                    ContextMenuItem::separator(),
                    ContextMenuItem::action("Reveal in Library", RevealInLibrary),
                ]);
                if self.assistant_shown() {
                    items.push(ContextMenuItem::separator());
                    items.push(
                        ContextMenuItem::action("Assistant", ToggleAssistant).checked(
                            self.right_panel_shown() == Some(super::RightPanel::Assistant),
                        ),
                    );
                }
                items
            }
            MenuKind::Zoom => self.zoom_menu_items(cx),
            MenuKind::Statistics => {
                let weak = cx.weak_entity();
                let on = self.settings.status_words;
                vec![
                    ContextMenuItem::section("Shown in the status bar"),
                    ContextMenuItem::new("Word Count", move |_, cx| {
                        weak.update(cx, |this, cx| {
                            this.write_setting(keys::STATUS_WORDS, &!on, cx)
                        })
                        .ok();
                    })
                    .checked(on),
                ]
            }
            MenuKind::Save
            | MenuKind::Page
            | MenuKind::Limit
            | MenuKind::Table
            | MenuKind::Book => Vec::new(),
        }
    }

    /// The menus of the title and the status bar items while a book is open:
    /// the title's has everything there is to do with a book, the place's
    /// going about in it, the zoom's the reader's.
    fn book_menu_items_of(&self, kind: MenuKind, cx: &mut Context<Self>) -> Vec<ContextMenuItem> {
        match kind {
            MenuKind::Title => {
                let mut items = vec![ContextMenuItem::action("Rename…", RenameDocument)];
                items.extend(self.book_menu_items());
                items.push(ContextMenuItem::separator());
                items.push(ContextMenuItem::action(
                    "Reveal in Library",
                    RevealInLibrary,
                ));
                items
            }
            MenuKind::Book => self.book_place_items(),
            MenuKind::Save => vec![ContextMenuItem::action("Save Now", SaveNow)],
            MenuKind::Zoom => self.zoom_menu_items(cx),
            MenuKind::Statistics | MenuKind::Page | MenuKind::Limit | MenuKind::Table => Vec::new(),
        }
    }

    /// The menus of the title and the status bar items while a whiteboard is
    /// open (section 1): the title's has what can be done with a whiteboard,
    /// the save state's Save Now, the counts' the elements by kind, the
    /// zoom's Excalidraw's zoom.
    fn board_menu_items(&self, kind: MenuKind, cx: &mut Context<Self>) -> Vec<ContextMenuItem> {
        match kind {
            MenuKind::Title => {
                let mut items = vec![
                    ContextMenuItem::action("Rename…", RenameDocument),
                    ContextMenuItem::submenu("Add", super::board::board_add_items()),
                ];
                items.extend(super::board::board_title_items(false, self.can_print(cx)));
                if self.assistant_shown() {
                    items.push(ContextMenuItem::separator());
                    items.push(
                        ContextMenuItem::action("Assistant", ToggleAssistant).checked(
                            self.right_panel_shown() == Some(super::RightPanel::Assistant),
                        ),
                    );
                }
                items
            }
            MenuKind::Zoom => self.zoom_menu_items(cx),
            MenuKind::Save => vec![ContextMenuItem::action("Save Now", SaveNow)],
            MenuKind::Statistics => {
                let Some(scene) = self.board_scene() else {
                    return Vec::new();
                };
                let summary = scene.summary();
                let mut items = vec![ContextMenuItem::section("On this whiteboard")];
                // As the listing and agents count: a label is part of its
                // shape or arrow, and said apart.
                let labels = match summary.labels {
                    0 => String::new(),
                    n => format!(" with {}", super::counted(n as usize, "label", "labels")),
                };
                items.push(ContextMenuItem::new(
                    format!(
                        "{}{labels}",
                        super::counted(summary.elements as usize, "element", "elements")
                    ),
                    |_, _: &mut gpui::App| {},
                ));
                for (kind, count) in &summary.by_type {
                    let (one, many) = super::board::kind_words(kind);
                    items.push(ContextMenuItem::new(
                        super::counted(*count as usize, one, many),
                        |_, _: &mut gpui::App| {},
                    ));
                }
                items.push(ContextMenuItem::new(
                    super::counted(summary.words as usize, "word", "words"),
                    |_, _: &mut gpui::App| {},
                ));
                items
            }
            MenuKind::Page | MenuKind::Limit | MenuKind::Table | MenuKind::Book => Vec::new(),
        }
    }

    /// The choices of the character limit: off, and every network with its
    /// limit. The one in force is checked.
    fn limit_items(&self, cx: &mut Context<Self>) -> Vec<ContextMenuItem> {
        let current = self.settings.character_limit;
        let weak = cx.weak_entity();
        std::iter::once(None)
            .chain(SocialNetwork::ALL.into_iter().map(Some))
            .map(|choice: Option<SocialNetwork>| {
                let label = match choice {
                    None => "Off".to_string(),
                    Some(network) => format!("{} ({})", network.name(), network.limit()),
                };
                let weak = weak.clone();
                ContextMenuItem::new(label, move |_, cx| {
                    weak.update(cx, |this, cx| {
                        this.write_setting(keys::CHARACTER_LIMIT, character_limit_name(choice), cx)
                    })
                    .ok();
                })
                .checked(choice == current)
            })
            .collect()
    }

    /// Where the control of the workspace menu `kind` (the title, an item
    /// of the status bar) was drawn in the last frame; `None` when it was
    /// not drawn.
    pub fn menu_anchor(&self, kind: MenuKind) -> Option<Bounds<Pixels>> {
        self.anchors.get(kind)
    }

    /// Opens the workspace menu `kind`: at `anchor` (the pointer of a
    /// right-click), or without one at its control, where it was drawn
    /// last. Returns whether a menu opened (it does not when the menu has
    /// nothing to act on, or its control is not on screen).
    pub fn open_menu(
        &mut self,
        kind: MenuKind,
        anchor: Option<MenuAnchor>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let items = self.menu_items(kind, cx);
        let anchor = anchor.or_else(|| self.anchors.get(kind).map(MenuAnchor::Below));
        let (false, Some(anchor)) = (items.is_empty(), anchor) else {
            return false;
        };
        ContextMenu::open(anchor, items, window, cx);
        true
    }

    /// Hands the other crates what the app adds to their menus. They
    /// cannot know about comments, exporting or version history
    /// themselves; each of them asks through its hook when a menu is about
    /// to open. Called once, from [`Workspace::new`].
    pub(super) fn extend_the_menus_of_other_crates(&mut self, cx: &mut Context<Self>) {
        // The text: comments. "Add comment" is offered whenever the text
        // menu is, and dimmed when there is nothing to anchor a comment to
        // (the comments panel knows: a selection, or the word at the
        // caret, in a document that can be changed).
        // And the assistant, while it is shown: "Ask the Assistant" opens
        // the quick chat on the selection (or at the caret, for a plain
        // question).
        let panel = self.comments.downgrade();
        let workspace = cx.weak_entity();
        self.tools.update(cx, |tools, _| {
            tools.set_text_menu_extension(move |request, _, cx| {
                let Some(panel) = panel.upgrade() else {
                    return Vec::new();
                };
                let can_comment = panel.read(cx).can_add_comment(cx);
                let mut items = vec![
                    ContextMenuItem::action("Add Comment", comments::AddComment)
                        .disabled(!can_comment),
                ];
                if let Some(thread) = request.comments.first().copied() {
                    items.push(ContextMenuItem::action(
                        "Go to Comment",
                        comments::GoToThread::new(thread),
                    ));
                }
                let assistant = workspace
                    .upgrade()
                    .is_some_and(|workspace| workspace.read(cx).assistant_shown());
                if assistant {
                    items.push(ContextMenuItem::action(ASK_THE_ASSISTANT, AskAssistant));
                }
                items
            });
        });

        // The text, on a word marked as misspelled: the suggestions, Learn
        // Spelling and Ignore Spelling lead the menu, as in every Mac app.
        // The checker composes them; with nothing marked under the pointer
        // (or the caret, for the keyboard) it has none.
        if let Some(spell) = &self.spell {
            let spell = spell.downgrade();
            self.tools.update(cx, |tools, _| {
                tools.set_text_menu_leading_extension(move |request, _, cx| {
                    spell
                        .update(cx, |spell, cx| spell.context_menu_items(request, cx))
                        .unwrap_or_default()
                });
            });
        }

        // The format bar over a selection made with the mouse: the same
        // "Add Comment", as a button between "turn into" and "more". The
        // composer then takes the keyboard and the bar goes by itself.
        // Beside it, while the assistant is shown: "Ask the Assistant",
        // which opens the quick chat on that selection.
        let panel = self.comments.downgrade();
        let workspace = cx.weak_entity();
        self.tools.update(cx, |tools, _| {
            tools.set_format_bar_extension(move |_, cx| {
                let Some(panel) = panel.upgrade() else {
                    return Vec::new();
                };
                let mut buttons = vec![
                    FormatBarButton::action("Add Comment", comments::AddComment)
                        .icon(IconName::Comment)
                        .disabled(!panel.read(cx).can_add_comment(cx)),
                ];
                let assistant = workspace
                    .upgrade()
                    .is_some_and(|workspace| workspace.read(cx).assistant_shown());
                if assistant {
                    buttons.push(
                        FormatBarButton::action(ASK_THE_ASSISTANT, AskAssistant)
                            .icon(IconName::Sparkle),
                    );
                }
                buttons
            });
        });

        // A row of the library: export and version history; on the row of a
        // page with an address, the address; on the library and a folder,
        // "Import Page…" (with a page engine) and "Import Book…", which add
        // them there. A book has no versions: its row has what it has.
        let weak = cx.weak_entity();
        self.panel.update(cx, |panel, _| {
            panel.set_menu_extension(move |target, _, cx| match target {
                LibraryMenuTarget::Document(id) => {
                    let book = weak
                        .upgrade()
                        .is_some_and(|this| this.read(cx).is_book(id, cx));
                    if book {
                        return book_row_items(&weak, id, cx);
                    }
                    let (export, history) = (weak.clone(), weak.clone());
                    let source = weak.upgrade().and_then(|this| {
                        this.read(cx)
                            .library
                            .read(cx)
                            .document_meta(id)
                            .ok()
                            .filter(|meta| meta.kind == innerword_library::DocumentKind::Page)
                            .and_then(|meta| meta.source_url)
                    });
                    let mut items = vec![
                        ContextMenuItem::new("Export…", move |window, cx| {
                            export
                                .update(cx, |this, cx| {
                                    this.show_export(ExportTarget::Document(id), window, cx)
                                })
                                .ok();
                        }),
                        ContextMenuItem::new("Version History…", move |window, cx| {
                            history
                                .update(cx, |this, cx| this.show_version_history_of(id, window, cx))
                                .ok();
                        }),
                    ];
                    if let Some(source) = source {
                        let (copied, opened) = (source.clone(), source);
                        let workspace = weak.clone();
                        items.push(ContextMenuItem::new("Copy Page Address", move |_, cx| {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(copied.clone()));
                            workspace
                                .update(cx, |this, cx| {
                                    this.show_toast(
                                        Toast::new("Copied the page's address.")
                                            .duration(std::time::Duration::from_secs(3)),
                                        cx,
                                    )
                                })
                                .ok();
                        }));
                        items.push(ContextMenuItem::new(
                            "Open Page Address in Browser",
                            move |_, cx| cx.open_url(&opened),
                        ));
                    }
                    items
                }
                LibraryMenuTarget::Folder(id) => {
                    let (export, import) = (weak.clone(), weak.clone());
                    let mut items = vec![ContextMenuItem::new(
                        "Export Folder…",
                        move |window, cx| {
                            export
                                .update(cx, |this, cx| {
                                    this.show_export(ExportTarget::Folder(id), window, cx)
                                })
                                .ok();
                        },
                    )];
                    if crate::pages::engine(cx).is_some() {
                        items.push(ContextMenuItem::new("Import Page…", move |window, cx| {
                            import
                                .update(cx, |this, cx| {
                                    this.choose_pages_to_import(Some(id), window, cx)
                                })
                                .ok();
                        }));
                    }
                    items.push(import_book_item(&weak, Some(id)));
                    items
                }
                LibraryMenuTarget::Library => {
                    let mut items = Vec::new();
                    if crate::pages::engine(cx).is_some() {
                        let import = weak.clone();
                        items.push(ContextMenuItem::new("Import Page…", move |window, cx| {
                            import
                                .update(cx, |this, cx| {
                                    this.choose_pages_to_import(None, window, cx)
                                })
                                .ok();
                        }));
                    }
                    items.push(import_book_item(&weak, None));
                    items
                }
                _ => Vec::new(),
            });
        });
    }

    // ----- the commands behind the menus -------------------------------------------

    /// Saves the open document now and says so. The text is saved as it is
    /// written anyway; this is for the moment someone wants to be sure.
    pub fn save_now_and_say_so(&mut self, cx: &mut Context<Self>) {
        if self.session.is_none() {
            return;
        }
        if self.flush(cx) {
            self.show_toast(
                Toast::new("Saved")
                    .success()
                    .duration(std::time::Duration::from_millis(1500)),
                cx,
            );
        }
        // A failed save has said so itself, and is retried.
    }

    /// Shows the open document's row in the library and gives the library
    /// the keyboard.
    pub fn reveal_in_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.open_item_id() else {
            self.show_toast(Toast::new("No document is open"), cx);
            return;
        };
        self.reveal_document_row(id, window, cx);
    }

    fn reveal_document_row(&mut self, id: DocumentId, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss_modal(window, cx);
        if !self.settings.sidebar_visible {
            self.set_sidebar_visible(true, window, cx);
        }
        self.last_side_panel = SidePanel::Library;
        let panel = self.panel.clone();
        panel.update(cx, |panel, cx| {
            panel.show_tree(cx);
            panel.reveal_document(id, cx);
        });
        window.focus(&gpui::Focusable::focus_handle(panel.read(cx), cx));
        cx.notify();
    }

    /// Starts renaming the open document: its row in the library becomes a
    /// field with the name selected.
    pub fn rename_document(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.open_item_id() else {
            self.show_toast(Toast::new("Open a document to rename it"), cx);
            return;
        };
        self.reveal_document_row(id, window, cx);
        self.panel.update(cx, |panel, cx| {
            panel.begin_rename(LibraryItem::Document(id), window, cx);
        });
    }

    /// Opens the welcome document (of this name, or of the old name The
    /// Writer: `welcome::OLD_WELCOME_TITLE`). When it is no longer in the
    /// library (renamed, rewritten or trashed) a fresh one is written.
    pub fn open_welcome_document(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let existing = {
            let library = self.library.read(cx);
            let mut found = None;
            let tree = library.tree();
            let mut folders: Vec<&innerword_library::FolderNode> = tree.folders.iter().collect();
            let mut documents: Vec<&innerword_library::DocumentMeta> =
                tree.documents.iter().collect();
            while let Some(folder) = folders.pop() {
                documents.extend(folder.documents.iter());
                folders.extend(folder.folders.iter());
            }
            // The welcome document of this name first, else the one a
            // library of the old name has ("Welcome to The Writer").
            for meta in documents {
                if meta.title == welcome::WELCOME_TITLE {
                    found = Some(meta.id);
                    break;
                }
                if found.is_none() && welcome::is_welcome_title(&meta.title) {
                    found = Some(meta.id);
                }
            }
            found
        };
        let id = match existing {
            Some(id) => id,
            None => {
                let created = self.library.update(cx, |library, cx| {
                    welcome::create_welcome_document(library, cx)
                });
                match created {
                    Ok(meta) => meta.id,
                    Err(error) => {
                        self.toast_error(
                            format!("Could not write the welcome document: {error}"),
                            cx,
                        );
                        return;
                    }
                }
            }
        };
        self.open_document(id, true, window, cx);
    }

    /// Opens document `id` (when it is not the open one) and its version
    /// history: restoring a version puts it on screen, so the document has
    /// to be the open one.
    pub fn show_version_history_of(
        &mut self,
        id: DocumentId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.open_document(id, false, window, cx) {
            return;
        }
        if !self
            .modal_layer
            .read(cx)
            .is_open::<crate::version_history::VersionHistory>()
        {
            self.toggle_version_history(window, cx);
        }
    }

    // ----- action handlers ----------------------------------------------------------

    pub(crate) fn on_save_now(&mut self, _: &SaveNow, _: &mut Window, cx: &mut Context<Self>) {
        self.save_now_and_say_so(cx);
    }

    pub(crate) fn on_rename_document(
        &mut self,
        _: &RenameDocument,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.rename_document(window, cx);
    }

    pub(crate) fn on_reveal_in_library(
        &mut self,
        _: &RevealInLibrary,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reveal_in_library(window, cx);
    }

    pub(crate) fn on_open_welcome(
        &mut self,
        _: &OpenWelcomeDocument,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_welcome_document(window, cx);
    }
}
