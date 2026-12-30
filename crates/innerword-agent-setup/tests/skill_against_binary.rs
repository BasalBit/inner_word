//! The skill against the real `innerword` binary: every command the skill shows exists, and
//! every option its examples use is one the command takes.
//!
//! The binary is the one of this build (`cargo build -p innerword-cli` into the directory this
//! test was built into); the test builds it first, so it never checks a stale one. It is
//! only ever asked for help, and with a temporary library directory in its environment, so
//! the user's library is not opened whatever the binary does.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use innerword_agent_setup::{SkillSpec, example_lines, mentioned_commands};

/// `<target dir>/<profile>`, from the path of this test's own executable
/// (`<target dir>/<profile>/deps/<name>-<hash>`).
fn profile_dir() -> PathBuf {
    let exe = std::env::current_exe().expect("the path of the test executable");
    exe.parent()
        .and_then(Path::parent)
        .expect("target/<profile>/deps/<test>")
        .to_path_buf()
}

/// The `innerword` binary of this build, built now.
fn writer() -> &'static Path {
    static BINARY: OnceLock<PathBuf> = OnceLock::new();
    BINARY.get_or_init(|| {
        let profile_dir = profile_dir();
        let target_dir = profile_dir.parent().expect("the target directory");
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let mut build = Command::new(cargo);
        build
            .args(["build", "-p", "innerword-cli", "--bin", "innerword"])
            .arg("--target-dir")
            .arg(target_dir);
        if profile_dir
            .file_name()
            .is_some_and(|name| name == "release")
        {
            build.arg("--release");
        }
        let output = build.output().expect("run cargo build -p innerword-cli");
        assert!(
            output.status.success(),
            "cargo build -p innerword-cli failed:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let binary = profile_dir.join("innerword");
        assert!(
            binary.is_file(),
            "no innerword binary at {}",
            binary.display()
        );
        binary
    })
}

/// The help of a command, or of the tool when `words` is empty. Fails when the tool does.
fn help(words: &[String]) -> String {
    let library = tempfile::tempdir().expect("a temporary library directory");
    let output = Command::new(writer())
        .args(words)
        .arg("--help")
        .env("INNER_WORD_DATA_DIR", library.path())
        .env("HOME", library.path())
        .output()
        .expect("run innerword");
    assert!(
        output.status.success(),
        "innerword {} --help failed ({}): {}",
        words.join(" "),
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("help is text")
}

/// The words of an example line the way the shell would split them, without running it.
fn shell_words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut started = false;
    let mut quote: Option<char> = None;
    for c in line.chars() {
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) => word.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                started = true;
            }
            None if c.is_whitespace() => {
                if started || !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
                started = false;
            }
            None => word.push(c),
        }
    }
    assert!(quote.is_none(), "an open quote in: {line}");
    if started || !word.is_empty() {
        words.push(word);
    }
    words
}

#[test]
fn every_command_the_skill_shows_exists_in_the_binary() {
    let commands = mentioned_commands();
    assert!(commands.len() >= 25, "{commands:?}");
    for command in &commands {
        let text = help(command);
        // The help of a command starts with its full name. A word the tool does not know
        // after a group (`comment frobnicate`) gets the help of the group's list instead,
        // which this catches.
        let heading = format!("innerword {}:", command.join(" "));
        assert!(
            text.starts_with(&heading),
            "the skill shows \"innerword {}\", and the tool answers its --help with: {}",
            command.join(" "),
            text.lines().next().unwrap_or_default()
        );
    }
}

#[test]
fn every_option_the_examples_use_is_one_the_command_takes() {
    let commands = mentioned_commands();
    let overview = help(&[]);
    let mut checked = 0;
    for line in example_lines() {
        let words = shell_words(line);
        assert_eq!(words[0], "innerword");
        // A line without a command asks the tool itself for something (`innerword --help`).
        let none = Vec::new();
        let command = commands
            .iter()
            .filter(|command| words[1..].starts_with(command))
            .max_by_key(|command| command.len())
            .unwrap_or(&none);
        assert!(
            !command.is_empty() || words[1].starts_with("--"),
            "no command the skill shows in: {line}"
        );
        // The options a help text lists: the lines that start with one (`--old <text>`,
        // `-h, --help`), from the command's own help and from the options of every command.
        let text = help(command);
        let options: Vec<&str> = text
            .lines()
            .chain(overview.lines())
            .map(str::trim_start)
            .filter(|help_line| help_line.starts_with('-'))
            .filter_map(|help_line| {
                help_line
                    .split([' ', ','])
                    .find(|word| word.starts_with("--"))
            })
            .collect();
        for word in &words[1 + command.len()..] {
            if let Some(option) = word.strip_prefix("--") {
                assert!(
                    options.contains(&word.as_str()),
                    "\"{line}\" uses --{option}, which \"innerword {} --help\" does not list",
                    command.join(" ")
                );
                checked += 1;
            }
        }
    }
    assert!(checked >= 20, "{checked} options checked");
}

/// The exit codes the skill explains are the ones the tool documents: every code of the
/// tool has a line in the skill, the skill explains no code the tool does not have, and
/// each line speaks of what the tool says the code means.
#[test]
fn the_exit_codes_of_the_skill_are_the_ones_of_the_tool() {
    let overview = help(&[]);
    let codes = overview
        .split("Exit codes:")
        .nth(1)
        .expect("the overview lists the exit codes");
    let codes: String = codes.split_whitespace().collect::<Vec<_>>().join(" ");
    // "0 done, 1 failed, 2 wrong command line or request, ...": a code is a number that
    // opens the list or follows ", ", and its meaning runs to the next one.
    let mut of_the_tool: Vec<(u8, String)> = Vec::new();
    for part in codes.trim_end_matches('.').split(", ") {
        let (number, meaning) = part.split_once(' ').unwrap_or((part, ""));
        match number.parse::<u8>() {
            Ok(code) => of_the_tool.push((code, meaning.to_string())),
            // A comma inside a meaning ("9 in the trash, or not, and ...").
            Err(_) => {
                let last = of_the_tool.last_mut().expect("the list opens with a code");
                last.1.push_str(", ");
                last.1.push_str(part);
            }
        }
    }
    let numbers: Vec<u8> = of_the_tool.iter().map(|(code, _)| *code).collect();
    assert_eq!(
        numbers,
        (0..=15).collect::<Vec<u8>>(),
        "the exit codes of the tool changed: bring the skill up to date ({codes})"
    );

    let skill = SkillSpec::new("/Applications/Inner Word.app/Contents/MacOS/innerword")
        .unwrap()
        .render();
    let section = skill
        .split("## Exit codes")
        .nth(1)
        .expect("the skill has a part about exit codes");
    let of_the_skill: Vec<(u8, &str)> = section
        .lines()
        .filter_map(|line| line.strip_prefix("- "))
        .filter_map(|line| line.split_once(": "))
        .filter_map(|(number, meaning)| Some((number.parse::<u8>().ok()?, meaning)))
        .collect();
    assert_eq!(
        of_the_skill
            .iter()
            .map(|(code, _)| *code)
            .collect::<Vec<u8>>(),
        numbers,
        "the skill explains other exit codes than the tool has"
    );
    // A word of what the tool says each code means, which the line of the skill has too.
    for (code, word) in [
        (0, "done"),
        (1, "failed"),
        (2, "command line"),
        (3, "not found"),
        (4, "a name fits several items"),
        (5, "Inner Word is open"),
        (6, "not in the document"),
        (7, "occurs"),
        (8, "--permanently"),
        (9, "in the trash"),
        (10, "no library"),
        (11, "another tool is writing"),
        (12, "exists"),
        (13, "cannot be read"),
        (14, "kept whole"),
        (
            15,
            "a page, a whiteboard or a book where a document is needed",
        ),
    ] {
        let tool = &of_the_tool[code as usize].1;
        let skill = of_the_skill[code as usize].1;
        assert!(
            tool.contains(word),
            "the tool no longer says \"{word}\" for exit code {code}: {tool}"
        );
        assert!(
            skill.contains(word),
            "the skill does not say \"{word}\" for exit code {code}: {skill}"
        );
    }
}

/// The examples of pages run against the built tool, as an agent runs them: through the
/// shell (which turns `~` into the home directory), with the fake check
/// (`INNER_WORD_PAGE_CHECK=fake`, which a debug build reads), and a library, a home and a
/// temporary directory that exist only for this test. Each one has to succeed.
#[test]
fn the_examples_of_pages_run_against_the_built_tool() {
    let root = tempfile::tempdir().expect("a temporary directory");
    let root = root.path().canonicalize().unwrap();
    let (home, library, work, tmp) = (
        root.join("home"),
        root.join("library"),
        root.join("work"),
        root.join("tmp"),
    );
    for dir in [&home, &library, &work, &tmp, &home.join("Desktop")] {
        std::fs::create_dir_all(dir).unwrap();
    }
    let explainer = home.join("Downloads/explainer");
    std::fs::create_dir_all(&explainer).unwrap();
    std::fs::write(
        explainer.join("index.html"),
        "<!doctype html><title>Explainer</title><h1>How tides work</h1><p>The moon.</p>",
    )
    .unwrap();
    let second = work.join("second");
    std::fs::create_dir_all(&second).unwrap();
    std::fs::write(
        second.join("index.html"),
        "<title>Second</title><p>Two.</p>",
    )
    .unwrap();
    std::fs::write(
        work.join("pages.json"),
        r#"[{"path": "second", "source_url": "https://claude.ai/artifact/second"}]"#,
    )
    .unwrap();
    let run = |line: &str| {
        let output = Command::new("/bin/sh")
            .arg("-c")
            .arg(line)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &home)
            .env("TMPDIR", &tmp)
            .env("INNER_WORD_DATA_DIR", &library)
            .env("INNER_WORD_PAGE_CHECK", "fake")
            .current_dir(&work)
            .output()
            .expect("run the shell");
        assert!(
            output.status.success(),
            "{line}: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).expect("output is text")
    };
    let tool = format!("'{}'", writer().display());
    // The examples name page:12: eleven documents come first.
    for n in 1..=11 {
        run(&format!("{tool} create \"Note {n}\" --content \"Note.\""));
    }
    let examples: Vec<&str> = example_lines()
        .into_iter()
        .filter(|line| line.contains("page:12") || line.starts_with("innerword page"))
        .collect();
    assert!(examples.len() >= 5, "{examples:?}");
    let mut said = Vec::new();
    for line in examples {
        let line = line.replacen("innerword", &tool, 1);
        said.push(run(&line));
    }
    let all = said.concat();
    assert!(
        all.contains("added page:12 \u{201c}Explainer\u{201d} in Claude Pages"),
        "{all}"
    );
    assert!(
        all.contains("added page:13 \u{201c}Second\u{201d}"),
        "{all}"
    );
    assert!(all.contains("How tides work"), "{all}");
    assert!(home.join("Desktop/page.pdf").is_file());
}

/// The examples of tables run against the built tool, as an agent runs them: through the
/// shell, on a library, a home and a working directory that exist only for this test, with
/// the table files the examples name beside them. Each one has to succeed, and the table is
/// what the last of them said.
#[test]
fn the_examples_of_tables_run_against_the_built_tool() {
    let root = tempfile::tempdir().expect("a temporary directory");
    let root = root.path().canonicalize().unwrap();
    let (home, library, work, tmp) = (
        root.join("home"),
        root.join("library"),
        root.join("work"),
        root.join("tmp"),
    );
    for dir in [&home, &library, &work, &tmp] {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(
        work.join("prices.md"),
        "| Item | Price |\n| --- | ---: |\n| Ink | 12 |\n| Quill | 7 |\n",
    )
    .unwrap();
    std::fs::write(
        work.join("prices-old.md"),
        "| Item | Price |\n| --- | ---: |\n| Dye | 12 |\n| Quill | 7 |\n",
    )
    .unwrap();
    std::fs::write(
        work.join("prices-new.md"),
        "| Item | Price | Stock |\n| --- | ---: | --- |\n| Dye | 12 | 4 |\n| Quill | 7 | 0 |\n",
    )
    .unwrap();
    let run = |line: &str| {
        let output = Command::new("/bin/sh")
            .arg("-c")
            .arg(line)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &home)
            .env("TMPDIR", &tmp)
            .env("INNER_WORD_DATA_DIR", &library)
            .current_dir(&work)
            .output()
            .expect("run the shell");
        assert!(
            output.status.success(),
            "{line}: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).expect("output is text")
    };
    let tool = format!("'{}'", writer().display());
    // The examples name doc:12: eleven documents come first, and the twelfth is theirs.
    for n in 1..=11 {
        run(&format!("{tool} create \"Note {n}\" --content \"Note.\""));
    }
    run(&format!(
        "{tool} create \"Prices\" --content \"# Prices\\n\\nIntro.\\n\""
    ));
    // The three lines of the paragraph on tables: they start with the one that appends
    // the file of the table.
    let all = example_lines();
    let first = all
        .iter()
        .position(|line| line.contains("--file prices.md"))
        .expect("the skill shows a table appended from a file");
    let examples: Vec<&str> = all[first..first + 3].to_vec();
    assert!(examples[2].contains("prices-new.md"), "{examples:?}");
    for line in examples {
        run(&line.replacen("innerword", &tool, 1));
    }
    let markdown = run(&format!("{tool} get doc:12"));
    assert!(
        markdown.contains(
            "| Item | Price | Stock |\n| --- | ---: | --- |\n| Dye | 12 | 4 |\n| Quill | 7 | 0 |"
        ),
        "{markdown}"
    );
    let text = run(&format!("{tool} get doc:12 --format text"));
    assert!(text.contains("Dye\t12\t4"), "{text:?}");
    // What the skill says is refused is refused, with the exit code it names.
    let output = Command::new("/bin/sh")
        .arg("-c")
        .arg(format!("{tool} edit doc:12 --old 'Dye\t12' --new x"))
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &home)
        .env("INNER_WORD_DATA_DIR", &library)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
}

/// The bytes of a PNG file: `width` x `height` pixels in one colour, 8 bits a channel, its
/// pixel data stored without compression (a real picture file, as the tool reads one with
/// ImageIO, without a picture in the repository).
fn png(width: u32, height: u32, rgb: [u8; 3]) -> Vec<u8> {
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = u32::MAX;
        for byte in bytes {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }
    fn chunk(kind: &[u8; 4], data: &[u8], out: &mut Vec<u8>) {
        out.extend((data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend(data);
        out.extend(&body);
        out.extend(crc32(&body).to_be_bytes());
    }
    let mut row = vec![0u8];
    for _ in 0..width {
        row.extend(rgb);
    }
    let rows = row.repeat(height as usize);
    // A zlib stream of one stored block (the picture is small), and its checksum.
    assert!(rows.len() < 65_535);
    let mut packed = vec![0x78, 0x01, 1];
    packed.extend((rows.len() as u16).to_le_bytes());
    packed.extend((!(rows.len() as u16)).to_le_bytes());
    packed.extend(&rows);
    let (mut a, mut b) = (1u32, 0u32);
    for byte in &rows {
        a = (a + u32::from(*byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    packed.extend(((b << 16) | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::new();
    header.extend(width.to_be_bytes());
    header.extend(height.to_be_bytes());
    header.extend([8, 2, 0, 0, 0]);
    chunk(b"IHDR", &header, &mut out);
    chunk(b"IDAT", &packed, &mut out);
    chunk(b"IEND", &[], &mut out);
    out
}

/// The examples of whiteboards run against the built tool, as an agent runs them: through
/// the shell, with the fake printer of a whiteboard's PDF (`INNER_WORD_PAGE_CHECK=fake`,
/// which a debug build reads), and a library, a home and a temporary directory that exist
/// only for this test; the picture an example names is a PNG made here. Each one has to
/// succeed.
#[test]
fn the_examples_of_whiteboards_run_against_the_built_tool() {
    let root = tempfile::tempdir().expect("a temporary directory");
    let root = root.path().canonicalize().unwrap();
    let (home, library, work, tmp) = (
        root.join("home"),
        root.join("library"),
        root.join("work"),
        root.join("tmp"),
    );
    for dir in [&home, &library, &work, &tmp, &home.join("Desktop")] {
        std::fs::create_dir_all(dir).unwrap();
    }
    let picture = work.join("harbour.png");
    std::fs::write(&picture, png(96, 64, [30, 90, 160])).unwrap();
    let run = |line: &str| {
        let output = Command::new("/bin/sh")
            .arg("-c")
            .arg(line)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &home)
            .env("TMPDIR", &tmp)
            .env("INNER_WORD_DATA_DIR", &library)
            .env("INNER_WORD_PAGE_CHECK", "fake")
            .current_dir(&work)
            .output()
            .expect("run the shell");
        assert!(
            output.status.success(),
            "{line}: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).expect("output is text")
    };
    let tool = format!("'{}'", writer().display());
    // The examples name board:12: eleven documents come first.
    for n in 1..=11 {
        run(&format!("{tool} create \"Note {n}\" --content \"Note.\""));
    }
    let examples: Vec<&str> = example_lines()
        .into_iter()
        .filter(|line| line.contains("board:12") || line.starts_with("innerword board"))
        .collect();
    assert!(examples.len() >= 7, "{examples:?}");
    let mut said = Vec::new();
    for line in examples {
        let line = line
            .replacen("innerword", &tool, 1)
            .replace("/Users/ada/Pictures/harbour.jpg", picture.to_str().unwrap());
        said.push(run(&line));
    }
    let all = said.concat();
    assert!(
        all.contains("made board:12 \u{201c}Architecture\u{201d} in Sketches (empty)"),
        "{all}"
    );
    assert!(
        all.contains("added to board:12 \u{201c}Architecture\u{201d}: rectangle api (label)"),
        "{all}"
    );
    assert!(all.contains("image photo (harbour.png"), "{all}");
    assert!(all.contains("Before a drawing by Claude"), "{all}");
    assert!(all.contains("changed on board:12"), "{all}");
    assert!(all.contains("removed from board:12"), "{all}");
    assert!(all.contains("rectangle  api"), "the listing: {all}");
    assert!(home.join("Desktop/architecture.pdf").is_file());
}

/// The examples of books run against the built tool. The book they name is an EPUB made
/// here with the system's `zip` and added as the app adds one, because the tool adds none.
#[test]
fn the_examples_of_books_run_against_the_built_tool() {
    let root = tempfile::tempdir().expect("a temporary directory");
    let root = root.path().canonicalize().unwrap();
    let (home, library, epub, tmp) = (
        root.join("home"),
        root.join("library"),
        root.join("epub"),
        root.join("tmp"),
    );
    for dir in [
        &home.join("Desktop"),
        &library,
        &epub.join("META-INF"),
        &tmp,
    ] {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(epub.join("mimetype"), "application/epub+zip").unwrap();
    std::fs::write(
        epub.join("META-INF/container.xml"),
        r#"<container><rootfiles><rootfile full-path="book.opf"/></rootfiles></container>"#,
    )
    .unwrap();
    std::fs::write(
        epub.join("book.opf"),
        "<package><metadata><title>Alice</title><creator>Lewis Carroll</creator></metadata></package>",
    )
    .unwrap();
    let zipped = Command::new("/usr/bin/zip")
        .args(["-q", "-0", "-X", "../alice.epub", "mimetype"])
        .args(["META-INF/container.xml", "book.opf"])
        .current_dir(&epub)
        .status()
        .expect("run zip");
    assert!(zipped.success());
    let bytes = std::fs::read(root.join("alice.epub")).unwrap();
    // The examples name book:12: eleven documents come first.
    for n in 1..=11 {
        let made = Command::new(writer())
            .args(["create", &format!("Note {n}"), "--content", "Note."])
            .env_clear()
            .env("HOME", &home)
            .env("TMPDIR", &tmp)
            .env("INNER_WORD_DATA_DIR", &library)
            .output()
            .expect("run the tool");
        assert!(made.status.success());
    }
    {
        let mut store = innerword_store::Store::open(library.join("library.db")).unwrap();
        let sniffed = innerword_book::sniff(&mut std::io::Cursor::new(&bytes)).unwrap();
        let pieces =
            innerword_book::Pieces::read(&bytes[..], |piece| store.put_file(piece.bytes).map(drop))
                .unwrap();
        let manifest = innerword_book::Manifest::new("alice.epub", sniffed, pieces);
        let book = store
            .create_book(None, &manifest.title, &manifest.to_json())
            .unwrap();
        assert_eq!(book.id.0, 12);
    }
    let tool = format!("'{}'", writer().display());
    let examples: Vec<&str> = example_lines()
        .into_iter()
        .filter(|line| line.contains("book:12") || line.starts_with("innerword book"))
        .collect();
    assert_eq!(examples.len(), 4, "{examples:?}");
    let mut all = String::new();
    for line in examples {
        let output = Command::new("/bin/sh")
            .arg("-c")
            .arg(line.replacen("innerword", &tool, 1))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &home)
            .env("TMPDIR", &tmp)
            .env("INNER_WORD_DATA_DIR", &library)
            .current_dir(&root)
            .output()
            .expect("run the shell");
        assert!(
            output.status.success(),
            "{line}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        all.push_str(&String::from_utf8(output.stdout).expect("output is text"));
    }
    assert!(
        all.contains("book:12  Alice  Lewis Carroll  EPUB  not opened yet  no notes\n"),
        "{all}"
    );
    assert_eq!(
        std::fs::read(home.join("Desktop/alice.epub")).unwrap(),
        bytes
    );
    assert!(home.join("Desktop/alice-notes.md").is_file());
}

#[test]
fn shell_words_are_split_as_the_shell_splits_them() {
    assert_eq!(
        shell_words("innerword comment add doc:12 --quote \"a b\" --body 'c d' --author Claude"),
        vec![
            "innerword",
            "comment",
            "add",
            "doc:12",
            "--quote",
            "a b",
            "--body",
            "c d",
            "--author",
            "Claude"
        ]
    );
    assert_eq!(
        shell_words("innerword edit doc:1 --new \"\""),
        vec!["innerword", "edit", "doc:1", "--new", ""]
    );
}
