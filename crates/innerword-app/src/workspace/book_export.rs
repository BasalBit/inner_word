//! The export of a book (docs/books-design.md, section 6): its own file, as
//! it was imported and held against its hash, and its notes as Markdown.
//!
//! "Export…" on a book offers the two; "Export book file…" and "Export
//! notes…" go straight to one. The save panel asks where, a scripted run
//! writes into `INNER_WORD_EXPORT_DIR`. The book's file is put together on a
//! background thread through a read-only connection of its own, piece by
//! piece, under a name of its own first: a file that is not whole never
//! stands under the name that was chosen.

use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use gpui::{App, Context, SharedString, WeakEntity, Window, prelude::*, px};
use innerword_book::{Manifest, Note, notes_as_markdown, write_out};
use innerword_library::{
    DocumentId, Library,
    store::{FileId, ImageFile},
};
use innerword_ui::{IconName, Picker, PickerDelegate, PickerEntry, PickerItem, Toast};

use super::Workspace;
use crate::{export::short_path, settings::keys};

/// What of a book is exported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BookExportChoice {
    /// The file it was imported from, byte for byte.
    File,
    /// The notes, as Markdown.
    Notes,
}

impl BookExportChoice {
    fn label(self) -> &'static str {
        match self {
            BookExportChoice::File => "Book file (as it was imported)",
            BookExportChoice::Notes => "Notes as a Markdown file",
        }
    }
}

/// The picker of the export of a book.
pub struct BookExportDelegate {
    workspace: WeakEntity<Workspace>,
    book: DocumentId,
    heading: String,
    /// The two rows, each with what stands at its right.
    choices: [(BookExportChoice, String); 2],
    rows: Vec<(BookExportChoice, String)>,
}

/// The export picker of a book as a modal view.
pub type BookExportPicker = Picker<BookExportDelegate>;

impl PickerDelegate for BookExportDelegate {
    fn update_matches(&mut self, query: &str, _: &mut Window, _: &mut Context<Picker<Self>>) {
        let query = query.trim();
        self.rows = self
            .choices
            .iter()
            .filter(|(choice, detail)| {
                query.is_empty()
                    || crate::palette::words_match(query, &format!("{} {detail}", choice.label()))
            })
            .cloned()
            .collect();
    }

    fn entry_count(&self) -> usize {
        self.rows.len() + usize::from(!self.rows.is_empty())
    }

    fn entry(&self, ix: usize, _: &App) -> PickerEntry {
        if ix == 0 {
            return PickerEntry::Header(self.heading.clone().into());
        }
        let (choice, detail) = &self.rows[ix - 1];
        PickerItem::new(choice.label())
            .detail(detail.clone())
            .icon(match choice {
                BookExportChoice::File => IconName::Book,
                BookExportChoice::Notes => IconName::Export,
            })
            .into()
    }

    fn is_selectable(&self, ix: usize, _: &App) -> bool {
        ix > 0 && ix <= self.rows.len()
    }

    fn confirm(
        &mut self,
        ix: usize,
        _secondary: bool,
        window: &mut Window,
        cx: &mut Context<Picker<Self>>,
    ) -> bool {
        let Some((choice, _)) = ix.checked_sub(1).and_then(|ix| self.rows.get(ix)) else {
            return false;
        };
        let (choice, book) = (*choice, self.book);
        let workspace = self.workspace.clone();
        window.defer(cx, move |window, cx| {
            workspace
                .update(cx, |workspace, cx| {
                    workspace.export_book(book, choice, window, cx)
                })
                .ok();
        });
        false
    }

    fn placeholder(&self) -> SharedString {
        "Export book".into()
    }

    fn empty_text(&self, _query: &str) -> SharedString {
        "No export formats match".into()
    }
}

/// Where the pieces of a book come from while it is exported.
enum Bytes {
    File(ImageFile),
    Read(HashMap<String, Vec<u8>>),
}

impl Bytes {
    fn of(library: &Library, manifest: &Manifest) -> Bytes {
        match library.path() {
            Some(database) => Bytes::File(ImageFile::read_only(database)),
            None => Bytes::Read(
                manifest
                    .parts
                    .iter()
                    .filter_map(|part| {
                        let id = FileId::parse(&part.file)?;
                        let bytes = library.store().file_bytes(&id).ok().flatten()?;
                        Some((part.file.clone(), bytes))
                    })
                    .collect(),
            ),
        }
    }

    fn get(&self, hex: &str) -> io::Result<Option<Vec<u8>>> {
        match self {
            Bytes::File(file) => match FileId::parse(hex) {
                Some(id) => file
                    .file_bytes(&id)
                    .map_err(|error| io::Error::other(error.to_string())),
                None => Ok(None),
            },
            Bytes::Read(read) => Ok(read.get(hex).cloned()),
        }
    }
}

/// What is written, read while the workspace is at hand.
enum Content {
    Book(Box<Manifest>, Bytes),
    Notes(String),
}

impl Content {
    fn write(self, path: &Path) -> Result<(), String> {
        let mut name = path
            .file_name()
            .map(|name| name.to_os_string())
            .unwrap_or_default();
        name.push(format!(".part-{}", std::process::id()));
        let part = path.with_file_name(name);
        let written = self
            .write_into(&part)
            .and_then(|()| std::fs::rename(&part, path).map_err(|error| error.to_string()));
        if written.is_err() {
            std::fs::remove_file(&part).ok();
        }
        written
    }

    fn write_into(self, part: &Path) -> Result<(), String> {
        match self {
            Content::Notes(text) => std::fs::write(part, text).map_err(|error| error.to_string()),
            Content::Book(manifest, bytes) => {
                let file = std::fs::File::create(part).map_err(|error| error.to_string())?;
                let mut out = io::BufWriter::new(file);
                write_out(&manifest, |hex| bytes.get(hex), &mut out)
                    .map_err(|error| error.to_string())
            }
        }
    }
}

impl Workspace {
    /// Opens the export picker of book `id`.
    pub fn show_book_export(
        &mut self,
        id: DocumentId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let library = self.library.read(cx);
        let read = library.document(id).and_then(|stored| {
            let notes = library.book_notes(id)?;
            Ok((stored, notes.len()))
        });
        let (stored, notes) = match read {
            Ok(read) => read,
            Err(error) => {
                self.toast_error(format!("Could not export: {error}"), cx);
                return;
            }
        };
        let kind = Manifest::from_json(&stored.content)
            .map(|manifest| manifest.kind.label())
            .unwrap_or("File");
        let title = super::session_title(&stored.meta.title);
        let workspace = cx.weak_entity();
        self.modal_layer.update(cx, |layer, cx| {
            let picker = cx.new(|cx| {
                let choices = [
                    (BookExportChoice::File, kind.to_string()),
                    (
                        BookExportChoice::Notes,
                        super::counted(notes, "note", "notes"),
                    ),
                ];
                let delegate = BookExportDelegate {
                    workspace,
                    book: id,
                    heading: format!("“{title}”"),
                    rows: choices.to_vec(),
                    choices,
                };
                Picker::modal(delegate, window, cx)
                    .width(px(super::MODAL_WIDTH))
                    .max_visible_rows(4)
            });
            layer.show(picker, window, cx);
        });
    }

    pub(crate) fn export_book_file(
        &mut self,
        id: DocumentId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.export_book(id, BookExportChoice::File, window, cx);
    }

    pub(crate) fn export_book_notes(
        &mut self,
        id: DocumentId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.export_book(id, BookExportChoice::Notes, window, cx);
    }

    /// Exports book `id` as `choice` says. An open book is asked first for a
    /// note its page has not handed over yet.
    pub fn export_book(
        &mut self,
        id: DocumentId,
        choice: BookExportChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_modal(window, cx);
        let asks = choice == BookExportChoice::Notes
            && self.open_book_id() == Some(id)
            && self.book_ready();
        if !asks {
            self.export_book_now(id, choice, window, cx);
            return;
        }
        let collect = self.collect_book(id, cx);
        cx.spawn_in(window, async move |this, cx| {
            collect.await;
            this.update_in(cx, |this, window, cx| {
                this.export_book_now(id, choice, window, cx)
            })
            .ok();
        })
        .detach();
    }

    fn export_book_now(
        &mut self,
        id: DocumentId,
        choice: BookExportChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let library = self.library.read(cx);
        let read = library
            .document(id)
            .map_err(|error| error.to_string())
            .and_then(|stored| {
                let manifest =
                    Manifest::from_json(&stored.content).map_err(|error| error.to_string())?;
                Ok((stored.meta.title, manifest))
            });
        let (title, manifest) = match read {
            Ok(read) => read,
            Err(error) => {
                self.toast_error(format!("Could not export: {error}"), cx);
                return;
            }
        };
        let title = super::session_title(&title);
        let (name, content) = match choice {
            BookExportChoice::File => {
                let name = file_name_of(&manifest.name, &title);
                let bytes = Bytes::of(library, &manifest);
                (name, Content::Book(Box::new(manifest), bytes))
            }
            BookExportChoice::Notes => {
                let rows = match library.book_notes(id) {
                    Ok(rows) => rows,
                    Err(error) => {
                        self.toast_error(format!("Could not export: {error}"), cx);
                        return;
                    }
                };
                if rows.is_empty() {
                    self.say_about_page(super::NO_NOTES_YET, cx);
                    return;
                }
                let notes: Result<Vec<Note>, _> = rows
                    .iter()
                    .map(|row| {
                        Note::from_row(
                            &row.uid, &row.kind, &row.place, row.sort, &row.data, &row.quote,
                            &row.text,
                        )
                    })
                    .collect();
                let notes = match notes {
                    Ok(notes) => notes,
                    Err(error) => {
                        self.toast_error(
                            format!("Could not export: a note cannot be read ({error})"),
                            cx,
                        );
                        return;
                    }
                };
                (
                    format!("{} notes.md", crate::page_export::suggested_name(&title)),
                    Content::Notes(notes_as_markdown(&title, &manifest.authors, &notes)),
                )
            }
        };
        let scripted = crate::automation::export_directory();
        let receiver = scripted.is_none().then(|| {
            let directory = self.export_directory(cx);
            cx.prompt_for_new_path(&directory, Some(&name))
        });
        cx.spawn_in(window, async move |this, cx| {
            let chosen: PathBuf = match (scripted, receiver) {
                (Some(directory), _) => directory.join(&name),
                (None, Some(receiver)) => match receiver.await {
                    Ok(Ok(Some(path))) => path,
                    Ok(Err(error)) => {
                        this.update(cx, |this, cx| {
                            this.toast_error(format!("Could not open the save panel: {error}"), cx)
                        })
                        .ok();
                        return;
                    }
                    _ => return,
                },
                (None, None) => return,
            };
            let path = chosen.clone();
            let written = cx
                .background_spawn(async move { content.write(&path) })
                .await;
            this.update(cx, |this, cx| match written {
                Ok(()) => {
                    if let Some(parent) = chosen.parent() {
                        let parent = parent.to_string_lossy().to_string();
                        this.library
                            .update(cx, |library, cx| {
                                library.set_setting(keys::EXPORT_DIRECTORY, &parent, cx)
                            })
                            .ok();
                    }
                    let what = match choice {
                        BookExportChoice::File => format!("“{title}”"),
                        BookExportChoice::Notes => format!("the notes of “{title}”"),
                    };
                    this.show_toast(
                        Toast::new(format!("Exported {what} to {}.", short_path(&chosen)))
                            .success()
                            .duration(Duration::from_secs(8)),
                        cx,
                    );
                }
                Err(error) => this.toast_error(
                    format!("Could not export to {}: {error}", short_path(&chosen)),
                    cx,
                ),
            })
            .ok();
        })
        .detach();
    }
}

/// The name a book's file is exported under: the one it was imported with,
/// which came from outside and is only believed as far as a name goes.
fn file_name_of(name: &str, title: &str) -> String {
    let name: String = name
        .chars()
        .filter(|ch| !ch.is_control() && *ch != '/' && *ch != ':')
        .collect();
    let name = name.trim().trim_start_matches('.');
    if name.is_empty() {
        crate::page_export::suggested_name(title)
    } else {
        name.to_string()
    }
}
