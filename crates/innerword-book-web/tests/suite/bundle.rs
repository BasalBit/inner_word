//! dist/ against its manifest, its build info, its notices and what it is built from.

use std::collections::{BTreeMap, BTreeSet};

use innerword_book_web::{BOOK_JSON, BOOK_PATH, BRIDGE_NAME, FOLIATE_COMMIT, PDFJS_VERSION};

use super::{dist, files_under, read_json, sha256_hex, web};

#[test]
fn every_file_of_dist_is_in_the_manifest_with_its_size_and_sha256_and_nothing_else() {
    let manifest = read_json(&dist().join("MANIFEST.json"));
    let listed: BTreeMap<String, &serde_json::Value> = manifest["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| (f["path"].as_str().unwrap().to_string(), f))
        .collect();
    let on_disk: BTreeSet<String> = files_under(&dist())
        .into_iter()
        .filter(|p| p != "MANIFEST.json")
        .collect();
    let in_manifest: BTreeSet<String> = listed.keys().cloned().collect();
    assert_eq!(
        on_disk, in_manifest,
        "dist/ and MANIFEST.json name different files"
    );
    for (path, entry) in &listed {
        let bytes = std::fs::read(dist().join(path)).unwrap();
        assert_eq!(
            entry["bytes"].as_u64().unwrap(),
            bytes.len() as u64,
            "{path}: size"
        );
        assert_eq!(
            entry["sha256"].as_str().unwrap(),
            sha256_hex(&bytes),
            "{path}: sha256"
        );
    }
}

#[test]
fn every_file_has_the_media_type_of_its_ending() {
    let types = [
        (".html", "text/html; charset=utf-8"),
        (".js", "text/javascript; charset=utf-8"),
        (".mjs", "text/javascript; charset=utf-8"),
        (".css", "text/css; charset=utf-8"),
        (".wasm", "application/wasm"),
        (".json", "application/json"),
        (".bcmap", "application/octet-stream"),
        (".pfb", "application/octet-stream"),
        (".icc", "application/octet-stream"),
        (".txt", "text/plain; charset=utf-8"),
    ];
    let manifest = read_json(&dist().join("MANIFEST.json"));
    for entry in manifest["files"].as_array().unwrap() {
        let path = entry["path"].as_str().unwrap();
        let expected = types
            .iter()
            .find(|(ending, _)| path.ends_with(ending))
            .unwrap_or_else(|| panic!("{path}: an ending the bundle may not have"))
            .1;
        assert_eq!(entry["type"].as_str().unwrap(), expected, "{path}");
    }
}

/// A source changed without `node build.mjs` fails here (and `node build.mjs --check`
/// holds the rest: that dist/ is what the inputs build).
#[test]
fn the_build_info_names_every_input_under_web_with_its_sha256() {
    let info = read_json(&dist().join("BUILD-INFO.json"));
    let inputs = info["inputs"].as_object().unwrap();
    let mut expected: BTreeSet<String> = ["package.json", "package-lock.json", "build.mjs"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    for dir in ["src", "vendor", "licenses"] {
        for file in files_under(&web().join(dir)) {
            expected.insert(format!("{dir}/{file}"));
        }
    }
    let listed: BTreeSet<String> = inputs.keys().cloned().collect();
    assert_eq!(
        listed, expected,
        "BUILD-INFO.json and web/ name different inputs: run node build.mjs"
    );
    for (path, sha) in inputs {
        let bytes = std::fs::read(web().join(path)).unwrap();
        assert_eq!(
            sha.as_str().unwrap(),
            sha256_hex(&bytes),
            "web/{path} changed since dist/ was built: run node build.mjs"
        );
    }
}

#[test]
fn the_versions_are_exact_and_agree() {
    let package = read_json(&web().join("package.json"));
    let lock = read_json(&web().join("package-lock.json"));
    let info = read_json(&dist().join("BUILD-INFO.json"));
    for group in ["dependencies", "devDependencies"] {
        for (name, version) in package[group].as_object().unwrap() {
            let version = version.as_str().unwrap();
            assert!(
                version.split('.').count() == 3
                    && version.bytes().all(|c| c.is_ascii_digit() || c == b'.'),
                "{name}: {version} is a range"
            );
            assert_eq!(
                lock["packages"][format!("node_modules/{name}")]["version"],
                version
            );
            assert_eq!(info["versions"][name], version);
        }
    }
    assert_eq!(package["dependencies"]["pdfjs-dist"], PDFJS_VERSION);
    assert_eq!(info["versions"]["foliate-js"], FOLIATE_COMMIT);
    assert!(
        std::fs::read_to_string(web().join("build.mjs"))
            .unwrap()
            .contains(&format!("FOLIATE_COMMIT = \"{FOLIATE_COMMIT}\""))
    );
}

#[test]
fn nothing_vendored_is_there_unused_and_nothing_left_out_came_in() {
    let info = read_json(&dist().join("BUILD-INFO.json"));
    let used: BTreeSet<String> = info["vendored"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| file.as_str().unwrap().to_string())
        .collect();
    let there: BTreeSet<String> = files_under(&web().join("vendor"))
        .into_iter()
        .filter(|file| !file.ends_with("LICENSE"))
        .map(|file| format!("vendor/{file}"))
        .collect();
    assert_eq!(used, there);
    for (name, times) in info["patches"].as_object().unwrap() {
        assert_eq!(times, 1, "{name}");
    }
    assert_eq!(info["patches"].as_object().unwrap().len(), 6);
    for file in files_under(&dist()) {
        for unwanted in [".map", "sandbox", "quickjs", "LiberationSans"] {
            assert!(!file.contains(unwanted), "{file}");
        }
    }
    // What pdf.js asks for by itself.
    for needed in [
        "pdfjs/pdf.worker.min.mjs",
        "pdfjs/pdf.renderer.min.mjs",
        "pdfjs/cmaps/UniJIS-UTF16-H.bcmap",
        "pdfjs/standard_fonts/FoxitSymbol.pfb",
        "pdfjs/wasm/jbig2.wasm",
        "pdfjs/wasm/openjpeg.wasm",
    ] {
        assert!(dist().join(needed).is_file(), "{needed}");
    }
}

#[test]
fn the_page_has_no_script_of_its_own_in_it() {
    let page = std::fs::read_to_string(dist().join("index.html")).unwrap();
    assert_eq!(page.matches("<script").count(), 2);
    for script in page.split("<script").skip(1) {
        let (tag, rest) = script.split_once('>').unwrap();
        assert!(tag.contains(" src=\"") && !tag.contains("//"), "{tag}");
        assert!(rest.starts_with("</script>"), "{rest}");
    }
    let page = page.to_lowercase();
    for handler in [
        " onload",
        " onclick",
        " onerror",
        "javascript:",
        "http:",
        "https:",
    ] {
        assert!(!page.contains(handler), "{handler}");
    }
}

#[test]
fn the_constants_are_the_ones_of_the_pages_javascript() {
    let source = |name: &str| std::fs::read_to_string(web().join("src").join(name)).unwrap();
    assert!(source("bridge.js").contains(&format!("BRIDGE_NAME = \"{BRIDGE_NAME}\"")));
    assert!(source("boot.js").contains(&format!("messageHandlers.{BRIDGE_NAME}.")));
    let main = source("main.js");
    assert!(main.contains(&format!("fetch(\"{BOOK_JSON}\")")));
    assert!(main.contains(&format!("url: \"{BOOK_PATH}\"")));
}

#[test]
fn the_notices_have_every_licence() {
    let notices = std::fs::read_to_string(dist().join(innerword_book_web::NOTICES)).unwrap();
    for line in [
        format!("pdf.js (pdfjs-dist) {PDFJS_VERSION}: Apache-2.0"),
        format!("foliate-js {FOLIATE_COMMIT}: MIT"),
        "zip.js (in foliate-js): BSD-3-Clause".to_string(),
        "fflate (in foliate-js): MIT".to_string(),
        "Adobe's CMap resources (pdfjs/cmaps/): BSD-3-Clause".to_string(),
        "Foxit's symbol fonts (pdfjs/standard_fonts/Foxit*): BSD-3-Clause".to_string(),
    ] {
        assert!(notices.contains(&line), "{line}");
    }
    for text in [
        "Copyright (c) 2022 John Factotum",
        "Apache License",
        "Gildas Lormeau",
        "Arjun Barrett",
        "Denis Pushkarev",
        "Redistribution and use in source and binary forms",
    ] {
        assert!(notices.contains(text), "{text}");
    }
    assert!(!notices.contains("GNU GENERAL PUBLIC LICENSE"));
}

/// Where `name` stands as an identifier of its own in minified code (not part of a longer
/// name, not a property after a dot), with the text that follows it.
fn identifier_uses<'a>(text: &'a str, name: &str) -> Vec<&'a str> {
    let part = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'$';
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = text[from..].find(name).map(|i| i + from) {
        let end = at + name.len();
        let before = at.checked_sub(1).map(|i| bytes[i]);
        let after = bytes.get(end).copied();
        if !before.is_some_and(|c| part(c) || c == b'.') && !after.is_some_and(part) {
            found.push(&text[end..(end + 40).min(text.len())]);
        }
        from = end;
    }
    found
}

#[test]
fn nothing_in_the_bundle_evaluates_a_string() {
    // The view's policy has no eval but WebAssembly's. What is left is counted exactly, so
    // that a new one (an upgrade of a library) fails here and is read.
    let mut function_calls = 0;
    for file in files_under(&dist()) {
        if !file.ends_with(".js") && !file.ends_with(".mjs") {
            continue;
        }
        let text = std::fs::read_to_string(dist().join(&file)).unwrap();
        assert!(!text.contains("new Function("), "{file} has new Function");
        for timer in ["setTimeout(", "setInterval(", ".constructor("] {
            for quote in ['"', '\'', '`'] {
                assert!(
                    !text.contains(&format!("{timer}{quote}")),
                    "{file} runs a string in {timer}"
                );
            }
        }
        for after in identifier_uses(&text, "Function") {
            if after.starts_with('(') {
                // core-js's `Function("return this")()`, never reached in a window or a
                // worker: `self` is there and is taken first.
                assert!(
                    after.starts_with(r#"("return this")()"#),
                    "{file} calls Function{after}"
                );
                function_calls += 1;
            }
        }
        for after in identifier_uses(&text, "eval") {
            assert!(!after.starts_with('('), "{file}: eval{after}");
        }
    }
    // pdf.js's own three parts (the page's, the worker's, the renderer's) and its viewer.
    assert_eq!(function_calls, 4, "core-js's, one per copy of it");
}
