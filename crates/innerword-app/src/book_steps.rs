//! The `book:` steps of a scripted run (`crate::automation`; the grammar is
//! in `docs/books-design.md`, section 6).
//!
//! | Step | What it does |
//! |---|---|
//! | `book:import:<path>` | adds the file as Import Book… does once it is chosen, waits until that is over, and logs what came of it: `book: added book:12 “Walden” 0.4 MB` |
//! | `book:wait[:<ms>]` | waits until the open book's page posted `ready` (20 s unless given) |
//! | `book:go:<fraction>` | goes to a place of the book as a jump does (`0.5`: the middle) |
//! | `book:turn:<n>` | turns `n` pages on, or back when `n` is below zero, one by one, as the reader does |
//! | `book:press:<keys>` | sends real key events to the web view (`right shift-space p`), as AppKit hands them to the first responder; not the menu bar's half |
//! | `book:scroll:<points a second>[:<ms>]` | scrolls with real events of a trackpad (up below zero), in strokes of the fingers with a rest after each, for a second unless given; says how the picture on the screen followed |
//! | `book:ink:<json>` | chooses the tool by its key and drags the left button over the page: `{"tool": "pencil", "points": [[0.2, 0.2], …]}`, in shares of the view |
//! | `book:notes` | asks the page for what it has not handed over, and logs the notes as Markdown |
//! | `book:js:<script>` | evaluates a script in the page and logs the answer |

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, anyhow, bail};
use gpui::{AnyWindowHandle, AsyncApp};
use innerword_book::Place;
use innerword_book_web::calls::{Call, Turn};

use crate::workspace::BookOutcome;

/// What a `book:` step does.
#[derive(Clone, Debug, PartialEq)]
pub enum BookStep {
    Import(PathBuf),
    Wait(Duration),
    Go(f64),
    Turn(i32),
    Press(String),
    Scroll { speed: i32, how_long: Duration },
    Ink { tool: String, points: Vec<[f64; 2]> },
    Notes,
    Js(String),
}

/// How long `book:wait` waits unless the step says otherwise.
pub const BOOK_WAIT: Duration = Duration::from_secs(20);

/// Between two turns: a page is laid out and says where it is.
const TURN_PAUSE: Duration = Duration::from_millis(250);

/// How often a trackpad says how far the fingers moved, how long one stroke
/// of them is, and how long they rest before the next.
const FINGERS_TELL: Duration = Duration::from_millis(8);
const STROKE: Duration = Duration::from_millis(450);
const FINGERS_REST: Duration = Duration::from_millis(250);

/// Reads the part of a `book:` step after `book:`.
pub fn parse(arg: &str, unescape: impl Fn(&str) -> String) -> Result<BookStep> {
    let (what, rest) = arg.split_once(':').unwrap_or((arg, ""));
    let rest = rest.trim();
    Ok(match what.trim() {
        "import" if !rest.is_empty() => BookStep::Import(PathBuf::from(unescape(rest))),
        "wait" if rest.is_empty() => BookStep::Wait(BOOK_WAIT),
        "wait" => BookStep::Wait(Duration::from_millis(
            rest.parse().context("expected milliseconds")?,
        )),
        "go" => {
            let fraction: f64 = rest.parse().context("expected a fraction from 0 to 1")?;
            if !(0. ..=1.).contains(&fraction) {
                bail!("book:go: {rest} is not between 0 and 1");
            }
            BookStep::Go(fraction)
        }
        "turn" => BookStep::Turn(rest.parse().context("expected a number of pages")?),
        "press" if !rest.is_empty() => BookStep::Press(rest.to_string()),
        "ink" if !rest.is_empty() => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Ink {
                #[serde(default)]
                tool: Option<String>,
                points: Vec<[f64; 2]>,
            }
            let ink: Ink = serde_json::from_str(rest).context(
                "book:ink: expected {\"tool\": \"pencil\", \"points\": [[0.2, 0.2], [0.4, 0.3]]}",
            )?;
            let tool = ink.tool.unwrap_or_else(|| "pencil".to_string());
            if !["pencil", "highlighter", "eraser"].contains(&tool.as_str()) {
                bail!("book:ink: {tool:?} does not draw (pencil, highlighter, eraser)");
            }
            if ink.points.is_empty() {
                bail!("book:ink: no points");
            }
            BookStep::Ink {
                tool,
                points: ink.points,
            }
        }
        "scroll" => {
            let (speed, how_long) = rest.split_once(':').unwrap_or((rest, "1000"));
            BookStep::Scroll {
                speed: speed.parse().context("expected points a second")?,
                how_long: Duration::from_millis(how_long.parse().context("expected milliseconds")?),
            }
        }
        "notes" => BookStep::Notes,
        "js" if !rest.is_empty() => BookStep::Js(unescape(rest)),
        other => bail!(
            "unknown book step {other:?} (import:<path>, wait, go:<fraction>, turn:<n>, \
             press:<keys>, scroll:<points a second>, ink:<json>, notes, js:<script>)"
        ),
    })
}

/// Carries out one `book:` step.
pub async fn run(step: BookStep, window: AnyWindowHandle, cx: &mut AsyncApp) -> Result<()> {
    let workspace = cx
        .update(|_| window.downcast::<crate::Workspace>())?
        .ok_or_else(|| anyhow!("the window does not show a workspace"))?;
    let pause = |cx: &mut AsyncApp, how_long| cx.background_executor().timer(how_long);
    match step {
        BookStep::Import(path) => {
            let path = std::path::absolute(&path).unwrap_or(path);
            let answer = workspace.update(cx, |workspace, window, cx| {
                workspace.import_books(vec![path], Vec::new(), None, window, cx)
            })?;
            let Some(answer) = answer else {
                bail!("book:import: books are being added already");
            };
            let Some(report) = answer.await else {
                bail!("book:import: nothing came of it");
            };
            for book in &report.books {
                match &book.outcome {
                    BookOutcome::Added { id, bytes } => eprintln!(
                        "[automation] book: added book:{} “{}” {:.1} MB",
                        id.0,
                        book.name,
                        *bytes as f64 / 1e6
                    ),
                    BookOutcome::AlreadyThere { id, from_trash } => eprintln!(
                        "[automation] book: book:{} “{}” was there already{}",
                        id.0,
                        book.name,
                        if *from_trash { ", in the trash" } else { "" }
                    ),
                    BookOutcome::NotAdded { sentence } => {
                        eprintln!("[automation] book: not added: {sentence}")
                    }
                    BookOutcome::Cancelled => eprintln!("[automation] book: cancelled"),
                }
            }
        }
        BookStep::Wait(limit) => {
            let started = std::time::Instant::now();
            loop {
                let (open, ready, state) = workspace.update(cx, |workspace, window, cx| {
                    (
                        workspace.open_book_id().is_some(),
                        workspace.book_ready(),
                        workspace.describe_book(window, cx),
                    )
                })?;
                if !open {
                    bail!("book:wait: no book is open");
                }
                if ready {
                    eprintln!(
                        "[automation] book: ready after {:.0} ms",
                        started.elapsed().as_secs_f64() * 1000.
                    );
                    break;
                }
                if started.elapsed() > limit {
                    bail!(
                        "book:wait: the book was not ready within {} ms ({state})",
                        limit.as_millis()
                    );
                }
                pause(cx, Duration::from_millis(20)).await;
            }
        }
        BookStep::Go(fraction) => {
            workspace.update(cx, |workspace, _, cx| {
                workspace.go_in_book(&Place::at_fraction(fraction), cx)
            })?;
            pause(cx, TURN_PAUSE).await;
        }
        BookStep::Turn(pages) => {
            let turn = if pages < 0 {
                Turn::Previous
            } else {
                Turn::Next
            };
            for _ in 0..pages.unsigned_abs() {
                workspace.update(cx, |workspace, _, cx| {
                    workspace.tell_book(Call::Turn(turn), cx)
                })?;
                pause(cx, TURN_PAUSE).await;
            }
        }
        BookStep::Press(keys) => {
            let view = workspace.update(cx, |workspace, _, _| workspace.book_native_view())?;
            let Some(view) = view else {
                bail!("book:press: no book is shown in WebKit");
            };
            for stroke in keys.split_whitespace() {
                crate::board_steps::press(view, stroke)?;
                pause(cx, Duration::from_millis(80)).await;
            }
        }
        BookStep::Scroll { speed, how_long } => {
            use crate::board_steps::{Fingers, scrolled, wheel};
            let Some(view) =
                workspace.update(cx, |workspace, _, _| workspace.book_native_view())?
            else {
                bail!("book:scroll: no book is shown in WebKit");
            };
            let begun = Instant::now();
            let from = scrolled(view);
            let (mut sent, mut steps) = (0, 0);
            // How long the picture on the screen took to follow a new stroke, and how long it
            // stood still in the middle of one.
            let (mut follows, mut stood) = (0, 0);
            while begun.elapsed() < how_long {
                let stroke = Instant::now();
                let mut fingers = Fingers::Down;
                let mut gone = 0;
                let (mut at, mut since, mut moves) = (scrolled(view), stroke, false);
                while stroke.elapsed() < STROKE {
                    // As far as the fingers are by now: a timer comes late.
                    let now = (stroke.elapsed().as_secs_f64() * f64::from(speed)) as i32;
                    if now != gone {
                        // The first event of a stroke has a distance, as a trackpad's has: by it
                        // WebKit chooses what the whole stroke scrolls.
                        wheel(view, fingers, now - gone)?;
                        (fingers, gone) = (Fingers::Move, now);
                    }
                    pause(cx, FINGERS_TELL).await;
                    let is = scrolled(view);
                    let still = since.elapsed().as_millis();
                    let longest = if moves { &mut stood } else { &mut follows };
                    *longest = still.max(*longest);
                    if is != at {
                        (at, since, moves) = (is, Instant::now(), true);
                        steps += 1;
                    }
                }
                wheel(view, Fingers::Up, 0)?;
                sent += gone;
                pause(cx, FINGERS_REST).await;
            }
            eprintln!(
                "[automation] book: scrolled {sent} points; the picture moved {:.0} in {steps} \
                 steps, followed a stroke after {follows} ms at most, stood still {stood} ms at most",
                scrolled(view).unwrap_or(0.) - from.unwrap_or(0.),
            );
        }
        BookStep::Ink { tool, points } => {
            let Some(view) =
                workspace.update(cx, |workspace, _, _| workspace.book_native_view())?
            else {
                bail!("book:ink: no book is shown in WebKit");
            };
            let size = evaluate("[innerWidth, innerHeight]", &workspace, cx).await?;
            // A script's answer comes as text, written as JSON.
            let [width, height]: [f64; 2] = serde_json::from_str::<String>(&size)
                .and_then(|size| serde_json::from_str(&size))
                .with_context(|| format!("book:ink: the page's size is {size}"))?;
            let key = match tool.as_str() {
                "highlighter" => "h",
                "eraser" => "e",
                _ => "p",
            };
            crate::board_steps::press(view, key)?;
            pause(cx, TURN_PAUSE).await;
            let points: Vec<[f64; 2]> = points
                .iter()
                .map(|[x, y]| [x * width, y * height])
                .collect();
            crate::board_steps::drag(view, &points)?;
            eprintln!("[automation] book: ink over {} points", points.len());
            pause(cx, TURN_PAUSE).await;
        }
        BookStep::Notes => {
            let collect = workspace.update(cx, |workspace, _, cx| {
                workspace
                    .open_book_id()
                    .map(|id| workspace.collect_book(id, cx))
            })?;
            let Some(collect) = collect else {
                bail!("book:notes: no book is open");
            };
            let saved = collect.await;
            let text = workspace.update(cx, |workspace, _, _| workspace.book_notes_text())?;
            eprintln!(
                "[automation] book: notes{}\n{text}",
                if saved { "" } else { " (not saved)" }
            );
        }
        BookStep::Js(script) => {
            let answer = evaluate(&script, &workspace, cx).await?;
            eprintln!("[automation] book: js answered {answer}");
        }
    }
    Ok(())
}

/// What `script` came to in the page of the open book.
async fn evaluate(
    script: &str,
    workspace: &gpui::WindowHandle<crate::Workspace>,
    cx: &mut AsyncApp,
) -> Result<String> {
    let answer = workspace.update(cx, |workspace, _, _| workspace.evaluate_in_page(script))?;
    let Some(answer) = answer else {
        bail!("no book is shown");
    };
    Ok(match answer.await {
        Some(Ok(value)) => format!("{value:?}"),
        Some(Err(error)) => bail!("the script failed: {error}"),
        None => bail!("the page gave no answer"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_steps_of_a_book_are_read() {
        let parse = |arg: &str| parse(arg, |text| text.to_string());
        assert_eq!(
            parse("import:/tmp/a.pdf").unwrap(),
            BookStep::Import(PathBuf::from("/tmp/a.pdf"))
        );
        assert_eq!(parse("wait").unwrap(), BookStep::Wait(BOOK_WAIT));
        assert_eq!(parse("go:0.5").unwrap(), BookStep::Go(0.5));
        assert_eq!(parse("turn:-3").unwrap(), BookStep::Turn(-3));
        assert_eq!(
            parse("scroll:-2500:4000").unwrap(),
            BookStep::Scroll {
                speed: -2500,
                how_long: Duration::from_secs(4)
            }
        );
        assert_eq!(
            parse("scroll:600").unwrap(),
            BookStep::Scroll {
                speed: 600,
                how_long: Duration::from_secs(1)
            }
        );
        assert!(parse("scroll:fast").is_err());
        assert_eq!(parse("notes").unwrap(), BookStep::Notes);
        assert_eq!(
            parse("ink:{\"points\": [[0.1, 0.2]]}").unwrap(),
            BookStep::Ink {
                tool: "pencil".into(),
                points: vec![[0.1, 0.2]]
            }
        );
        for wrong in [
            "",
            "import",
            "go:2",
            "turn:x",
            "ink:{}",
            "ink:{\"points\": []}",
            "read",
        ] {
            assert!(parse(wrong).is_err(), "{wrong:?} was read");
        }
    }
}
