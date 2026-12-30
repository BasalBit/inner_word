//! What an open book has to store and has not stored yet: the reader's
//! place, and the notes that were made, changed or deleted.
//!
//! Every write says the whole of what it is about (a note, not a change of
//! it), so writing one twice does no harm, and a newer one takes the place of
//! an older one that waits. What a write could not store stays here until it
//! could ([`BookWrites::after`]).

use innerword_book::{Note, Place};
use innerword_library::{
    BookNote, BookReading, DocumentId, NewBookNote, NewBookPlace,
    store::{Store, StoreError},
};

use crate::books;

/// A place to store, in the words of [`NewBookPlace`].
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PlaceWrite {
    pub place: Place,
    pub label: String,
    pub by_reading: bool,
}

/// A note to store, or the uid of one to delete.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum NoteWrite {
    Put(Note),
    Delete(String),
}

impl NoteWrite {
    pub fn uid(&self) -> &str {
        match self {
            NoteWrite::Put(note) => &note.uid,
            NoteWrite::Delete(uid) => uid,
        }
    }
}

/// The writes of one book that wait, or that one background write carries.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BookWrites {
    /// The furthest place the reader read to, when it is not where they are
    /// now, and where they are: at most two, in this order.
    places: Vec<PlaceWrite>,
    /// At most one for each note.
    notes: Vec<NoteWrite>,
}

/// What came of writing [`BookWrites`].
#[derive(Debug, Default)]
pub(crate) struct Written {
    /// The reading as the row has it now, when the place was stored.
    pub reading: Option<BookReading>,
    /// What could not be stored.
    pub failed: BookWrites,
    /// Why the first of them could not.
    pub why: Option<String>,
    /// The book is not in the library any more: nothing can be stored.
    pub gone: bool,
}

impl BookWrites {
    pub fn is_empty(&self) -> bool {
        self.places.is_empty() && self.notes.is_empty()
    }

    /// The reader is at `place` now.
    pub fn at(&mut self, place: PlaceWrite) {
        // Of the places before, only the furthest one they read to counts
        // still: it is what "furthest read" becomes.
        let furthest = self
            .places
            .drain(..)
            .filter(|before| before.by_reading)
            .max_by(|a, b| a.place.fraction.total_cmp(&b.place.fraction))
            .filter(|before| !place.by_reading || before.place.fraction > place.place.fraction);
        self.places.extend(furthest);
        self.places.push(place);
    }

    /// A note was made or changed, or deleted.
    pub fn note(&mut self, write: NoteWrite) {
        self.notes.retain(|before| before.uid() != write.uid());
        self.notes.push(write);
    }

    /// `older` is still to be written, before what is here: whatever here is
    /// about the same thing says it newer.
    pub fn after(&mut self, older: BookWrites) {
        let newer = std::mem::replace(self, older);
        for place in newer.places {
            self.at(place);
        }
        for note in newer.notes {
            self.note(note);
        }
    }

    /// Writes everything through `store`, each by itself, so that one that
    /// cannot be stored keeps no other from it. Only when another program is
    /// writing to the library the rest is not tried: each of a page full of
    /// strokes would wait for as long, and at an end of the app the window
    /// with it.
    pub fn write(self, store: &mut Store, id: DocumentId, fail: bool) -> Written {
        self.write_with(fail, |write| match write {
            OneWrite::Place(place) => store.set_book_place(id, &place).map(Some),
            OneWrite::Put(note) => store.put_book_note(id, &note).map(|_| None),
            OneWrite::Delete(uid) => store.delete_book_note(id, uid).map(|_| None),
        })
    }

    /// Writes everything with `write`.
    pub fn write_with(
        self,
        fail: bool,
        mut write: impl FnMut(OneWrite<'_>) -> Result<Option<BookReading>, StoreError>,
    ) -> Written {
        let mut done = Written::default();
        let mut busy = false;
        let mut one = |write_one: OneWrite<'_>, done: &mut Written| -> bool {
            if busy {
                return false;
            }
            if fail {
                done.why
                    .get_or_insert_with(|| books::FAILED_ON_PURPOSE.to_string());
                return false;
            }
            match write(write_one) {
                Ok(reading) => {
                    if reading.is_some() {
                        done.reading = reading;
                    }
                    true
                }
                Err(StoreError::NotFound { .. }) => {
                    done.gone = true;
                    true
                }
                Err(error) => {
                    busy = error.is_busy();
                    done.why.get_or_insert_with(|| books::why(&error));
                    false
                }
            }
        };
        for place in self.places {
            let json = place.place.to_json();
            let stored = one(
                OneWrite::Place(NewBookPlace {
                    place: &json,
                    fraction: place.place.fraction,
                    label: &place.label,
                    by_reading: place.by_reading,
                }),
                &mut done,
            );
            // One that failed is written again later: what came after it has to be written
            // after it again, or the reader would be back at the older one.
            if !stored || !done.failed.places.is_empty() {
                done.failed.at(place);
            }
        }
        for note in self.notes {
            let stored = match &note {
                NoteWrite::Put(note) => {
                    let (place, data) = (note.place.to_json(), note.data_json());
                    one(
                        OneWrite::Put(NewBookNote {
                            uid: &note.uid,
                            kind: note.kind().as_str(),
                            place: &place,
                            sort: note.sort,
                            data: &data,
                            quote: &note.quote,
                            text: &note.text,
                        }),
                        &mut done,
                    )
                }
                NoteWrite::Delete(uid) => one(OneWrite::Delete(uid), &mut done),
            };
            if !stored {
                done.failed.note(note);
            }
        }
        done
    }

    /// What [`Self::to_json`] wrote; `None` when some of it cannot be read.
    pub fn from_json(kept: &serde_json::Value) -> Option<BookWrites> {
        let list = |name: &str| kept.get(name)?.as_array();
        let mut writes = BookWrites::default();
        for place in list("places")? {
            writes.places.push(PlaceWrite {
                place: Place::from_json(&place.get("place")?.to_string()).ok()?,
                label: place.get("label")?.as_str()?.to_string(),
                by_reading: place.get("read")?.as_bool()?,
            });
        }
        for note in list("notes")? {
            writes.note(NoteWrite::Put(Note::from_json(&note.to_string()).ok()?));
        }
        for uid in list("deleted_notes")? {
            writes.note(NoteWrite::Delete(uid.as_str()?.to_string()));
        }
        Some(writes)
    }

    /// Without what the library was told later than `then`: `reading` and
    /// `notes` as it has them.
    pub fn not_newer_there(
        mut self,
        then: i64,
        reading: Option<&BookReading>,
        notes: &[BookNote],
    ) -> BookWrites {
        if reading.is_some_and(|reading| reading.updated_at > then) {
            self.places.clear();
        }
        self.notes.retain(|write| {
            let there = notes.iter().find(|note| note.uid == write.uid());
            there.is_none_or(|note| note.updated_at <= then)
        });
        self
    }

    /// Everything here as JSON, for the file that keeps it when a book closes
    /// and the library would not take it.
    pub fn to_json(&self) -> serde_json::Value {
        let read = |json: String| {
            serde_json::from_str::<serde_json::Value>(&json).unwrap_or(serde_json::Value::Null)
        };
        let places: Vec<_> = self
            .places
            .iter()
            .map(|place| {
                serde_json::json!({
                    "place": read(place.place.to_json()),
                    "label": place.label,
                    "read": place.by_reading,
                })
            })
            .collect();
        let mut notes = Vec::new();
        let mut deleted = Vec::new();
        for note in &self.notes {
            match note {
                NoteWrite::Put(note) => notes.push(read(note.to_json())),
                NoteWrite::Delete(uid) => deleted.push(uid.clone()),
            }
        }
        serde_json::json!({ "places": places, "notes": notes, "deleted_notes": deleted })
    }
}

/// One write, for [`BookWrites::write_with`].
pub(crate) enum OneWrite<'a> {
    Place(NewBookPlace<'a>),
    Put(NewBookNote<'a>),
    Delete(&'a str),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(fraction: f64, by_reading: bool) -> PlaceWrite {
        PlaceWrite {
            place: Place::at_fraction(fraction),
            label: format!("{fraction}"),
            by_reading,
        }
    }

    fn fractions(writes: &BookWrites) -> Vec<f64> {
        writes.places.iter().map(|at| at.place.fraction).collect()
    }

    fn note(uid: u32, text: &str) -> NoteWrite {
        NoteWrite::Put(
            Note::from_json(&format!(
                r#"{{"uid":"{uid:032x}","kind":"text","place":{{"page":1,"y":0,"fraction":0.1}},"sort":0.1,"data":{{"color":"yellow"}},"quote":"","text":"{text}"}}"#
            ))
            .unwrap(),
        )
    }

    #[test]
    fn of_the_places_that_wait_the_last_and_the_furthest_read_are_kept() {
        let mut writes = BookWrites::default();
        writes.at(at(0.1, true));
        writes.at(at(0.2, true));
        assert_eq!(fractions(&writes), [0.2], "read on: the last says it all");
        writes.at(at(0.9, false));
        assert_eq!(fractions(&writes), [0.2, 0.9], "a jump is no reading");
        writes.at(at(0.5, false));
        assert_eq!(fractions(&writes), [0.2, 0.5]);
        writes.at(at(0.15, true));
        assert_eq!(fractions(&writes), [0.2, 0.15], "read on further back");
        writes.at(at(0.3, true));
        assert_eq!(fractions(&writes), [0.3]);
    }

    #[test]
    fn what_failed_goes_before_what_came_meanwhile_and_gives_way_to_it() {
        let mut failed = BookWrites::default();
        failed.at(at(0.4, true));
        failed.note(note(1, "old"));
        failed.note(note(2, "kept"));
        let mut writes = BookWrites::default();
        writes.at(at(0.1, false));
        writes.note(NoteWrite::Delete(format!("{:032x}", 1)));
        writes.after(failed);
        assert_eq!(fractions(&writes), [0.4, 0.1]);
        assert_eq!(
            writes.notes,
            [note(2, "kept"), NoteWrite::Delete(format!("{:032x}", 1))],
            "a note that was deleted meanwhile does not come back"
        );
    }

    #[test]
    fn a_write_that_fails_keeps_no_other_from_the_library() {
        let mut writes = BookWrites::default();
        writes.at(at(0.4, true));
        writes.note(note(1, "one"));
        writes.note(note(2, "two"));
        let mut stored = Vec::new();
        let done = writes.write_with(false, |write| match write {
            OneWrite::Put(note) if note.text == "one" => Err(StoreError::NoteOfAnotherBook {
                uid: note.uid.to_string(),
            }),
            OneWrite::Put(note) => {
                stored.push(note.text.to_string());
                Ok(None)
            }
            OneWrite::Place(place) => {
                stored.push(place.label.to_string());
                Ok(None)
            }
            OneWrite::Delete(_) => Ok(None),
        });
        assert_eq!(stored, ["0.4", "two"]);
        assert_eq!(done.failed.notes, [note(1, "one")]);
        assert!(done.why.is_some() && !done.gone);
    }

    #[test]
    fn a_file_is_read_as_it_was_written_and_says_nothing_over_what_came_later() {
        let mut writes = BookWrites::default();
        writes.at(at(0.6, true));
        writes.at(at(0.2, false));
        writes.note(note(1, "one"));
        writes.note(note(2, "two"));
        writes.note(NoteWrite::Delete(format!("{:032x}", 3)));
        assert_eq!(
            BookWrites::from_json(&writes.to_json()),
            Some(writes.clone())
        );
        let mut torn = writes.to_json();
        torn["notes"][1]["kind"] = serde_json::json!("scent");
        assert_eq!(BookWrites::from_json(&torn), None);

        let mut store = Store::open_in_memory().unwrap();
        let id = store
            .create_book(None, "Walden", r#"{"parts":[]}"#)
            .unwrap()
            .id;
        assert!(
            writes
                .clone()
                .write(&mut store, id, false)
                .failed
                .is_empty()
        );
        let reading = store.book_reading(id).unwrap().unwrap();
        let notes = store.book_notes(id).unwrap();
        let there = |then: i64| {
            let writes = writes.clone();
            writes.not_newer_there(then, Some(&reading), &notes)
        };
        assert_eq!(there(reading.updated_at.max(notes[1].updated_at)), writes);
        // Only what the library does not have at all is news.
        let mut gone = BookWrites::default();
        gone.note(NoteWrite::Delete(format!("{:032x}", 3)));
        assert_eq!(there(0), gone);
    }

    #[test]
    fn a_library_another_program_writes_to_is_waited_for_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.db");
        let mut store = Store::open(&path).unwrap();
        let id = store
            .create_book(None, "Walden", r#"{"parts":[]}"#)
            .unwrap()
            .id;
        let other = rusqlite::Connection::open(&path).unwrap();
        other.execute_batch("BEGIN IMMEDIATE").unwrap();
        let mut writes = BookWrites::default();
        writes.at(at(0.4, true));
        for uid in 0..20 {
            writes.note(note(uid, "a stroke"));
        }
        let begun = std::time::Instant::now();
        let done = writes.clone().write(&mut store, id, false);
        assert!(
            begun.elapsed().as_secs() < 9,
            "each waited by itself: {:?}",
            begun.elapsed()
        );
        assert_eq!(done.failed, writes, "all of it waits, in its order");
        assert!(done.why.is_some());
        other.execute_batch("ROLLBACK").unwrap();
        let done = done.failed.write(&mut store, id, false);
        assert!(done.failed.is_empty() && done.why.is_none());
        assert_eq!(store.book_notes(id).unwrap().len(), 20);
    }

    #[test]
    fn a_place_that_failed_is_never_stored_over_a_later_one() {
        let mut writes = BookWrites::default();
        writes.at(at(0.4, true));
        writes.at(at(0.1, false));
        // The library is busy for the first and not any more for the second.
        let mut library = Vec::new();
        let mut busy = true;
        let mut write = |write: OneWrite<'_>| {
            if let OneWrite::Place(place) = write {
                if std::mem::take(&mut busy) {
                    return Err(StoreError::EmptyName);
                }
                library.push(place.fraction);
            }
            Ok(None)
        };
        let done = writes.write_with(false, &mut write);
        done.failed.write_with(false, &mut write);
        assert_eq!(
            library.last(),
            Some(&0.1),
            "the reader is there: {library:?}"
        );
        assert!(library.contains(&0.4), "and had read that far: {library:?}");
    }
}
