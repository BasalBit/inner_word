//! Where a reader is in a book.

use serde::{Deserialize, Serialize, Serializer};

use crate::limits::{MAX_CFI_BYTES, MAX_PAGE};

/// A place in a book, as JSON:
///
/// - `{"page":131,"y":0.32,"fraction":0.33}` in a book whose pages stand still (a PDF, a
///   comic, an EPUB of fixed layout);
/// - `{"cfi":"epubcfi(/6/4!/4/2)","fraction":0.33}` in a flowing book;
/// - `{"fraction":0.33}` when nothing nearer is known.
///
/// Numbers are brought into their range when they are read: a view that answers 1.0000001
/// must not lose the place for it. What is no number at all, or names both a page and a
/// CFI, is refused.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "RawPlace", into = "RawPlace")]
pub struct Place {
    /// The exact place.
    pub spot: Spot,
    /// How far into the book it is, 0 to 1: where the reader goes when `spot` no longer
    /// resolves.
    pub fraction: f64,
}

/// The exact part of a [`Place`].
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Spot {
    /// The start of the book, or only its fraction is known.
    #[default]
    Unknown,
    /// A page of a book whose pages stand still.
    Page {
        /// The page, from 0.
        page: u32,
        /// How far down the page, as a share of its height.
        y: f64,
    },
    /// An EPUB CFI, `epubcfi(...)`: a place, or a range of words.
    Cfi(String),
}

#[derive(Serialize, Deserialize)]
struct RawPlace {
    /// Any number when it is read: `131.0` is a page too.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "whole"
    )]
    page: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    y: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cfi: Option<String>,
    fraction: f64,
}

fn whole<S: Serializer>(page: &Option<f64>, serializer: S) -> Result<S::Ok, S::Error> {
    page.map(|page| page as u32).serialize(serializer)
}

impl Place {
    /// The start of a book.
    pub fn start() -> Place {
        Place::at_fraction(0.0)
    }

    /// The place this far into a book, 0 to 1.
    pub fn at_fraction(fraction: f64) -> Place {
        Place {
            spot: Spot::Unknown,
            fraction: share(fraction),
        }
    }

    /// The page, from 0, in a book whose pages stand still.
    pub fn page(&self) -> Option<u32> {
        match self.spot {
            Spot::Page { page, .. } => Some(page),
            _ => None,
        }
    }

    /// The place as JSON, as it is stored.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("a place is always written")
    }

    /// Reads a place, or says what is wrong with it.
    pub fn from_json(json: &str) -> Result<Place, String> {
        serde_json::from_str(json).map_err(|error| error.to_string())
    }
}

/// A finite number brought into 0 to 1; what is no number is 0.
pub(crate) fn share(value: f64) -> f64 {
    if value.is_finite() {
        // Never -0.0, which would be written as such.
        value.clamp(0.0, 1.0) + 0.0
    } else {
        0.0
    }
}

impl TryFrom<RawPlace> for Place {
    type Error = String;

    fn try_from(raw: RawPlace) -> Result<Place, String> {
        let spot = match (raw.page, raw.cfi) {
            (Some(_), Some(_)) => return Err("a place has a page or a cfi, not both".into()),
            (Some(page), None) => {
                if !(page >= 0.0 && page <= f64::from(MAX_PAGE) && page.fract() == 0.0) {
                    return Err(format!("{page} is not the number of a page"));
                }
                Spot::Page {
                    page: page as u32,
                    y: share(raw.y.unwrap_or(0.0)),
                }
            }
            (None, Some(cfi)) => {
                if cfi.len() > MAX_CFI_BYTES || !cfi.starts_with("epubcfi(") || !cfi.ends_with(')')
                {
                    return Err("the cfi of a place is not an epubcfi(...)".into());
                }
                Spot::Cfi(cfi)
            }
            (None, None) => Spot::Unknown,
        };
        Ok(Place {
            spot,
            fraction: share(raw.fraction),
        })
    }
}

impl From<Place> for RawPlace {
    fn from(place: Place) -> RawPlace {
        let (page, y, cfi) = match place.spot {
            Spot::Unknown => (None, None, None),
            Spot::Page { page, y } => (Some(page), Some(y), None),
            Spot::Cfi(cfi) => (None, None, Some(cfi)),
        };
        RawPlace {
            page: page.map(f64::from),
            y,
            cfi,
            fraction: place.fraction,
        }
    }
}
