# Updating the app: design

> **Status, 2026-12-24.** Stage 1 is built and ships in **0.13.1**: the app looks for a
> newer version, tells the writer and opens the download page; the writer installs it by
> hand (section 15). 0.13.1 is the first version that carries the update key
> (`SUPublicEDKey`), so installed copies can be told of a later version only through a feed
> signed with that key. **Stages 2 and 3 are not built**: there is no
> `scripts/release-feed.sh`, so the first feeds are written by hand as 9.2 says, and there
> is no Sparkle, so nothing is installed by the app.

Before 0.13.1 Inner Word did not look for new versions. The README promised "no update
check". A new version reached a writer only when they looked at innerword.io or the GitHub
releases, downloaded the disk image and dragged the app over the old one.

With this design, once all three stages are built, the app updates itself:

- With the writer's consent, it asks innerword.io once a day whether a newer version is
  out.
- When one is out, it says so in a note.
- It installs the new version and relaunches only when the writer says so.
- Where it cannot install, it says that a version is out and opens the download page.
  That is an older macOS, a build signed ad hoc, and Linux and Windows until each has an
  installer.

This design follows the inspection of 2026-12-22 and the user's answer to it. The user
chose the recommended options and asked to keep in mind that the app ships on Linux
next and on Windows later. So:

- **Sparkle is the macOS installer**, as recommended.
- **Everything around it is built once and shared by every platform**: the feed, the
  key, the check, the question, the note, the commands, the settings and the way the app
  quits.
- **Only the step that replaces the program belongs to each platform.**

What does not change:

- There is no account, no telemetry and no crash report.
- Nothing about the writer, the Mac or the library leaves it.
- The product rules of CLAUDE.md still hold: keyboard and mouse are equals, and no text
  is ever lost.
- Tests and scripted runs never reach the network.
- The library's format stays the same.

## Decisions at a glance

| # | Question | Decision |
|---|---|---|
| 1 | What installs an update on macOS | **Sparkle 2**, the current release (2.11.x). It sits in `Contents/Frameworks` and is loaded at runtime, on macOS 12 and later, in a bundled build signed with the Developer ID. Nothing links against it, so `cargo build`, `cargo test` and debug builds have no updater (section 5). |
| 2 | Everywhere else | **A check written in Rust** that reads the same feed. When a version is out, it says so and opens the download page; it installs nothing (section 6). It serves macOS 10.15.7 to 11, builds signed ad hoc, and Linux and Windows builds until each has an installer. The app's floor stays macOS 10.15.7. |
| 3 | What every platform shares | **One feed format**: Sparkle's appcast. **One Ed25519 key**, made by Sparkle's `generate_keys`; WinSparkle reads the same format and the same key. One feed per platform and flavour. Release notes come from `CHANGELOG.md`. **One interface in the app**: the question, the note, the status bar item, the commands and the settings section. The installer is behind one seam, `updates::UpdateEngine`, as pages are behind `pages::PageEngine` (section 3). |
| 4 | Consent | Nothing is looked for until the writer agrees. The app asks once, at the second launch, in a dialog of its own; Sparkle's prompt is turned off. The answer belongs to the Mac and is changed in Settings > Updates. "Check for Updates…" by hand always works (4.1). |
| 5 | Installing | **Only when the writer says so**, and always **through the app's own quit routine**. A new `End::InstallUpdate` of `Workspace::end_then` collects a whiteboard's last gesture and saves everything before Sparkle may quit the app. The app is replaced after it has quit, at the same path (4.5). This version has no automatic install. |
| 6 | Where the feeds are | `https://innerword.io/updates/<platform>-<flavour>.xml`: `macos-universal` and `macos-arm64` now, later `linux-x86_64`, `windows-x64` and the others. They are files in `site/updates/`, deployed by `site.yml`. **Pushing a feed is what releases an update** (section 9). |
| 7 | Flavours | Both macOS disk images stay. Each build names its own feed (`SUFeedURL`, written by `scripts/bundle.sh`), so an arm64 install stays arm64. |
| 8 | Signing | The Ed25519 key is made once by the person who releases, on the Mac that notarises, kept in its keychain and backed up offline. That person holds both the update key and the Developer ID (decided on 2026-12-23, 9.1). A new script, `scripts/release-feed.sh`, downloads the published, notarised disk images from the GitHub release, signs each of them and each feed. So it needs neither the Developer ID nor the notary profile. The public key is in `packaging/Info.plist`. Signing moves to CI only when Linux and Windows builds come from there (9.6). |
| 9 | Builds a package manager updates | A build for a manager that updates it (Flathub, Snap, a distribution, Homebrew) carries **no feed address**. It carries a sentence set when it is built, and Settings > Updates shows that sentence. This is Zed's `ZED_UPDATE_EXPLANATION` (section 7). |
| 10 | Tests and scripted runs | They never reach the network. Tests install a fake engine; scripted runs and debug builds get none. A debug build reads a local feed named by `INNER_WORD_UPDATE_FEED`; a release build ignores that variable (section 11). |
| 11 | Linux | Decided with the port. A self-contained download (an AppImage or a folder) gets the Rust check at once, and later an installer of ours over the same feed and key. A package from a manager gets no updater (section 7). |
| 12 | Windows | Decided with the port. The lean is an installer of ours on the same feed and key, staged and swapped by a helper after the app quits, as Zed does. WinSparkle is the fallback (section 8). |
| 13 | Stages | 1: the shared core and the Rust check on every macOS, with the interface. 2: publishing (the key, the feeds, the script). 3: Sparkle on macOS 12 and later, then a rehearsal from one notarised build to the next. The plan was to ship all three together; stage 1 ships alone, in 0.13.1 (section 12). Linux and Windows come with their ports. |

## 1. Where things stand

(As they stood on 2026-12-22, before stage 1.)

- **No code looks for versions.** `git grep` on main finds no appcast, no Sparkle and no
  update check. "Privacy and network" in the README (`README.md:92`) lists every use of
  the network and begins with "no update check".
- **Releases are built in two places.**
  1. A `v*` tag starts `.github/workflows/release.yml`. It checks the tag against the
     crate's version, takes the notes from the CHANGELOG's section, and builds both disk
     images with `scripts/bundle.sh` (arm64, and `--universal`) on a macOS runner. It
     then writes `SHA256SUMS` and makes a draft release.
  2. The runner has no Developer ID, so those images are signed ad hoc. The notarised
     images are built on the Mac that signs, which is the Mac of the person who notarises
     and releases. There `bundle.sh` signs them with "Developer ID Application:
     BasalBit GmbH (679U5BD77D)", notarises them with the keychain profile
     `innerword-notary` and staples the ticket.
  3. The notarised images replace the ad-hoc ones before the release is published. The
     CHANGELOG records this for 0.12.1, replaced on 2026-12-15. 0.13.0's images were
     signed and notarised from the start.
- **The bundle.**
  - `bundle.sh` copies `packaging/Info.plist` and sets `CFBundleShortVersionString` and
    `CFBundleVersion` to the crate's version (`scripts/bundle.sh:350`–`353`). So
    `CFBundleVersion` only ever goes up, as an updater needs.
  - `LSMinimumSystemVersion` is 10.15.7.
  - One run of `bundle.sh` makes one flavour (`ARCH_LABEL`, `:270`).
- **The site.** `site.yml` publishes `site/` to innerword.io whenever a push to main
  touches `site/**`. Its download links point to GitHub's `releases/latest`.
- **The security policy.** `SECURITY.md:5` says only the latest release gets fixes, which
  makes updating part of security. `SECURITY.md:55` still says that releases are signed
  ad hoc; that line is out of date and is fixed with this work.
- **Writers on 0.13.0 and earlier have no updater.** They install the first version that
  has one by hand. That is 0.13.1, which tells of later versions and installs none: until a
  version with stage 3, each one is installed by hand.

## 2. What every updater here must respect

These hold on every platform. The sections after this one are built around them.

### 2.1 Never replace the program under a running app

`Assets::read` (`crates/innerword-board-web/src/lib.rs:186`) reads each file of the
whiteboard's editor from `Contents/Resources/Whiteboard` when the file is served. It
checks the file's size and hash against `MANIFEST.json`. Excalidraw loads most of its 128
chunks only when they are first used.

So if files are swapped under a running app, a whiteboard breaks until the next launch,
or runs half old and half new. **The program is replaced only after the app has quit.**

- Zed updates on macOS and Linux with an `rsync --delete` into the running app. That way
  is not ours.
- Sparkle's installer waits for the app to exit before it installs.

### 2.2 Replace the program at the same path

Agents' skills and MCP entries name the tool by its absolute path:
`DEFAULT_BINARY_PATH` (`crates/innerword-agent-setup/src/skill.rs:42`), or the path the
Agents panel shows. An update installed in another place would leave every agent's setup
pointing at the old copy. Sparkle replaces the bundle where it is.

### 2.3 Go through the app's quit routine

Only `quit::request` → `Workspace::end_then(End::Quit)`
(`crates/innerword-app/src/workspace/board.rs:4157`, `:4172`) asks an open whiteboard's
page for what it has not posted yet, and saves it. A quit the system starts reaches only
the quit hooks, and they have 100 ms (`crates/innerword-app/src/quit.rs`).

Sparkle's installer ends the app with an Apple quit event. It is sent from Sparkle's own
helper process (`-[NSRunningApplication terminate]`), so it is the second kind of quit.
The app must therefore have saved everything before it lets Sparkle go on. That is what
the postponed relaunch is for (5.4).

### 2.4 Agents' servers keep running the old version

An `innerword mcp` that an agent started is a long-running process of the old binary.

- **While the protocol stays the same, nothing happens.**
- **When a version changes `PROTOCOL_VERSION`** (5 today,
  `crates/innerword-agent/src/live/mod.rs:146`), the app refuses the old server whole.
  The server exits with code 5 and the sentence for "another version", until the agent
  restarts it.
- **The server's children are found by path.** `__page-check`, `__page-pdf` and
  `__board-pdf` are found through `current_exe`, whose path leads to the new binary after
  an update. So an old server reads a new child's report. The rule: a child's output stays
  readable by the version before it.
- **The skill takes care of itself.** It carries `APP_VERSION`, so the Agents panel
  offers the skill's update after an app update without anything more.

### 2.5 No network in tests or scripted runs

The updater is a seam (3.2), like the spell service, the print target and the page
engine:

- `main` installs the real engine, in a real launch of a bundled build only.
- Tests install a fake.
- Without either, there is no updater at all.

### 2.6 The setting belongs to the Mac, not to the library

One installed app opens any library (`INNER_WORD_DATA_DIR`). So the answer to the
question, and the time of the last look, are kept per user account on the machine (4.8),
never in `library.db`. A scripted run writes no user defaults: it has no engine, so it
writes nothing.

### 2.7 Keyboard and mouse are equals

Every action has:

- a command in the palette;
- a menu bar item or a row of the settings;
- a control for the pointer.

A toast's button cannot be reached from the keyboard, so each button of the note is
also a command. Cancel Printing works the same way.

### 2.8 Going back stays possible

The library takes its schema steps lazily: schema 5 at the first whiteboard, schema 6 at
the first table. So a library an update touched stays readable by the version before,
until content of a new kind is made in it. A release that adds such a step says so in its
notes. The disk images of earlier versions stay on GitHub.

### 2.9 Windows locks a running program

An agent's `innerword mcp` holds `innerword.exe` open for as long as the agent runs. An
installer that writes over the file fails, or asks for a restart (section 8).

## 3. The shape: one feed, one key, one interface, an installer per platform

### 3.1 What was weighed

- **Sparkle on macOS and the Rust check elsewhere (chosen).** Sparkle solves the parts of
  installing on a Mac that are hardest to get right:
  - an `/Applications` the writer cannot write to (Sparkle asks for an administrator);
  - an app run from the disk image, or translocated;
  - the new bundle's signature, checked against the old one with both Ed25519 and the
    Developer ID;
  - a progress window, deltas and phased rollouts.

  Its feed format and its key are also WinSparkle's (section 8). So the choice for
  macOS fixes the format and the key that Linux and Windows can use too.
- **Our own installer everywhere** (Zed's way). It would be one code path, with our own
  interface, on 10.15.7 too. But the Mac's security-critical edge cases would be ours
  instead of Sparkle's. (Velopack's macOS code shows what that takes: a swap with
  `renamex_np` and elevation through AppleScript's "with administrator privileges".)
- **Velopack.** MIT, a Rust core, all three platforms; the crate `velopack` is at
  1.2.161. Not chosen:
  - It checks only SHA-256 hashes read from an unsigned feed: no signature at all.
  - Its packaging needs the .NET 8 SDK.
  - `VelopackApp` must run first in `main`.
  - It makes only AppImages on Linux.
  - It would add a second feed format and no key.
- **`cargo-packager-updater`.** It updates only cargo-packager's own artefacts, signs with
  minisign, and its last release is 0.2.3 (2025-07-21). Not chosen.
- **`tauri-plugin-updater`.** It needs Tauri. Not chosen.
- **WinSparkle 0.9.4 for Windows.** Same feed, same key: section 8.
- **`gpui-updater` 0.4.4 and `rune-sparkle` 0.1.0.** Seen while researching, both young,
  not evaluated. `gpui-updater` is built for gpui 0.2.2: it reads Sparkle's and
  WinSparkle's feeds, checks Sparkle's Ed25519 signatures and hands macOS to Sparkle.
  Read it before writing stage 1. Depend on it only if its code keeps section 2: no
  network in tests, the app's quit routine, nothing replaced under a running app.

### 3.2 The pieces

**`crates/innerword-update`** is pure Rust, without GPUI. It builds and tests in
`target-pure` and depends on nothing of ours, as `innerword-page` doesn't. It holds:

- **The feed.** `Feed::read` reads Sparkle's appcast with `roxmltree`, already in the
  workspace through `innerword-export`. Per item it reads the version, the short version,
  `sparkle:minimumSystemVersion`, `sparkle:criticalUpdate` and the notes; per enclosure
  `sparkle:os`, the address, the length and `sparkle:edSignature`.
- **Versions.** Dotted numbers compared as numbers, as `CFBundleVersion` is written.
- **The choice.** `newest_for(&feed, &this_system)` returns the newest item for this
  platform and OS version that is newer than the running version, or nothing.
- **Signatures.** Ed25519 over a feed's signed part (6.1) and over a download (sections 7
  and 8), checked with the public key the build carries. One small dependency, pure Rust
  (`ed25519-dalek`).
- **The schedule.** When the next look is due, from the last look and a clock the caller
  gives.
- **The fetch.** A `Fetcher` trait with two implementations, and no others. `Curl` runs
  `curl` with fixed arguments (6.2). `Map` answers from memory, for tests.
- **The machine's settings.** A `MachineSettings` trait: in memory for tests, and a JSON
  file in the platform's config folder for Linux and Windows. The macOS one lives in the
  app, over user defaults (4.8).
- **Later**, the installers of Linux and Windows (sections 7 and 8).

**In the app:**

- `crates/innerword-app/src/updates.rs` holds the engine global, the commands and what
  `main` installs. Beside it:
  - `updates/sparkle.rs`, behind `cfg(target_os = "macos")`;
  - `updates/defaults.rs`, the Mac's settings over user defaults;
  - `updates/fake.rs`, the engine of the tests.
- `workspace/updates.rs` holds the question, the note, the status bar item, the rows of
  Settings > Updates and `End::InstallUpdate`.

**`UpdateEngine` is an app global**, like `PageEngine` and `PrintTarget`. It is one of:

| Engine | What it is |
|---|---|
| `Sparkle` | the framework, on macOS 12 and later |
| `Check` | the Rust check |
| `Fake` | tests: `updates::use_fake` |
| none | no updater |

Every engine answers the same few calls:

- `look(by_hand)`;
- `act()`, which brings Sparkle's window or opens the download page;
- `automatic()` / `set_automatic()`;
- `status()`: the last look, and the version found.

It tells the workspace what happened: found, nothing newer, could not look, ready to
quit and install.

The fake has levers for tests: a feed, a version that is "found", looks held back, and
an installer that records when it was told to go.

Dependency direction: `app → update`. `update` depends on nothing of ours.

### 3.3 Which run gets which engine

| Run | Engine |
|---|---|
| A test | the fake, where the test installs it; otherwise none |
| A scripted run (`INNER_WORD_AUTOMATION`) | none. In a debug build, `INNER_WORD_UPDATE_FEED` (a `file:` or `http://127.0.0.1` address) gives the Rust check against that feed, with its settings in memory. |
| `cargo run`, a debug build | none: it has no feed address (no `Info.plist`) |
| Bundled, Developer ID, macOS 12 or later, Sparkle loads | `Sparkle` |
| Bundled, Developer ID, macOS 10.15.7 to 11 | `Check` |
| Bundled, signed ad hoc | `Check` (`bundle.sh` embeds Sparkle only in Developer ID builds) |
| Linux or Windows, with a feed address | `Check`, until that platform's installer (sections 7 and 8) |
| No feed address | none. Settings > Updates shows the build's sentence when it has one (section 7). |

**The macOS floor for Sparkle is not written into the code.**

- `bundle.sh` reads the framework binary's minimum with `vtool -show-build`, as it
  already reads the app's slices (`scripts/bundle.sh:323`). It writes that minimum into
  `Info.plist` as `InnerWordSparkleMinimumSystemVersion`.
- The app compares it with `NSProcessInfo isOperatingSystemAtLeastVersion:` before it
  loads anything.

A later Sparkle that raises its floor again moves the line by itself.

## 4. In the app: the same on every engine

### 4.1 The question

**When it is asked.** At the second launch, and only while this Mac has no answer. It is
not asked at the first launch, which shows the welcome document; Sparkle and WinSparkle
wait for the second launch too. It is asked only in a run that has an engine, once the
window is up and no other modal is open. Otherwise it waits for the next launch.

**What it says.** It is a dialog of the modal layer:

> **Check for new versions automatically?**
> Once a day Inner Word can ask innerword.io whether a newer version is out. The request
> says which version and which download you have, and nothing about you or your library.
> When one is out, Inner Word tells you, and installs it only when you say so.

On the Rust check the last sentence is "…tells you, and opens the download page when you
say so."

**The answers.**

- `enter` or **Check Automatically** means yes.
- `escape`, **Don't Check** or a click outside means no.

Both are answers. They are kept and the question never comes again; Settings > Updates
changes the answer. A dialog that goes any other way (a key of the window opens something
else, the app is quit) has no answer, and the next launch asks again.

**Sparkle's own prompt is off.** `updaterShouldPromptForPermissionToCheckForUpdates:`
answers NO. The answer goes to Sparkle as `automaticallyChecksForUpdates`, which Sparkle
keeps in the app's user defaults. It is set only when the answer changes. Sparkle never
calls the delegate when `SUEnableAutomaticChecks` is in `Info.plist`, so that key is left
out (5.3).

### 4.2 Looking

**Scheduled looks**, only after a yes:

- On Sparkle, Sparkle's own schedule (`SUScheduledCheckInterval`, 86,400 s).
- On the Rust check, once a day, counted from the last look this Mac made. The first look
  of a launch comes a random 30 to 300 seconds after the launch, so that apps do not all
  ask in the same second. While the app stays open, it looks again every 24 hours.

**By hand**, always, whatever the answer was. A look the writer asks for is consent for
that look. It is reached from:

- the palette, "Check for updates";
- the menu bar, Inner Word > Check for Updates…;
- the row "Check now" of Settings > Updates.

**What a look by hand shows.**

- On Sparkle, Sparkle's window: the update with its notes, or "You're up to date".
- On the Rust check, a toast: "Inner Word 0.12.1 is the newest version.", or the note of
  4.3, or "Could not look for a new version: <curl's reason>."

**A scheduled look that fails says nothing to the writer.** It writes a line on stderr,
and the settings row shows when the last look succeeded.

### 4.3 Telling: the note, the status bar item, the commands, the menu bar

**The note.** A scheduled look that finds a version shows a toast: "Inner Word 0.13.0 is
out. You have 0.12.1." A critical update (`sparkle:criticalUpdate`) reads "Inner Word
0.13.1 is out and fixes a security problem." The note has one button:

- On Sparkle, **Install…**. It calls the controller's `checkForUpdates:`, which brings
  Sparkle's window with the notes and Install Update, Remind Me Later and Skip This
  Version.
- On the Rust check, **Download…**. It opens the download page (6.3).

The note comes once per version per launch.

**On Sparkle the found version arrives through gentle reminders:**

| Delegate method | What it does |
|---|---|
| `supportsGentleScheduledUpdateReminders` | answers YES |
| `standardUserDriverShouldHandleShowingScheduledUpdate:andInImmediateFocus:` | answers NO, so Sparkle shows nothing by itself |
| `standardUserDriverWillHandleShowingUpdate:forUpdate:state:` | brings the note and the status bar item |
| `standardUserDriverDidReceiveUserAttentionForUpdate:` | takes the note and the item away |
| `standardUserDriverWillFinishUpdateSession` | takes the note and the item away |

**The status bar item.** While a version has been found and not installed, the end of
the status bar shows "0.13.0 available", muted, before the sparkle.

- A click does what the note's button does.
- A right-click opens a menu: Install… or Download…, What's New, and Check for Updates.

This is the pointer's way to the update that does not go away with the toast.

**The commands.** All are in the palette's app category and have no default key; the list
of shortcuts has them "Anywhere".

| Command | When it has a handler |
|---|---|
| "Check for updates" | always, with an engine |
| "Install update…" (Sparkle) / "Download update…" (the Rust check) | only while a version has been found |
| "What's new in Inner Word" | always: opens the release page of the running version |

**The menu bar.** Inner Word > **Check for Updates…**, right after About Inner Word
(`crates/innerword-app/src/menus.rs:151`), where every Mac app has it. Without an engine
the item is greyed.

### 4.4 Settings > Updates

A section before "This document" (`SettingRow::section`,
`crates/innerword-app/src/settings_view.rs:276`). Its rows:

| Row | What it does |
|---|---|
| **Check for new versions automatically** | A switch: `space`, `left` / `right`, or a click. Turning it on also answers the question. |
| **Check now** | `enter` or a click. It says "Last checked today at 09:12: 0.12.1 is the newest.", "0.13.0 is out.", or "Not checked yet." |
| **The version** | "Inner Word 0.12.1". |

- **Automatic download and install is not offered in this version.**
  `SUAllowsAutomaticUpdates` is NO, so Sparkle's window does not offer it either.
- **A build that a manager updates** shows only one line in this section: the sentence it
  was built with, for example "This copy of Inner Word is updated by Flathub."
- **A debug build** has no section.

### 4.5 Installing through the quit routine

**The new end.** `End` (`crates/innerword-app/src/workspace/board.rs:4157`) gains
`InstallUpdate`, beside `CloseWindow` and `Quit`. It does everything `Quit` does:

- the whiteboard's page is asked first, within `VIEW_COLLECT_PATIENCE`;
- `keep_what_the_tools_hold`;
- the flush;
- the assistant's conversation is stored.

It then ends with the engine's go-ahead in place of `cx.quit()`. It sets `quit::request`'s
flag, so a `cmd-q` pressed while it waits quits at once, as a second `cmd-q` does today.

**On Sparkle**, step by step:

1. `updater:shouldPostponeRelaunchForUpdate:untilInvokingBlock:` answers YES and keeps
   the block.
2. The app runs `end_then(End::InstallUpdate)` the way `quit::request` runs a quit:
   deferred, on the workspace window.
3. When the end is reached, the app invokes the block.
4. Sparkle's helper sends the quit event. The quit hooks run, with nothing left to save.
5. Sparkle installs after the process has exited, and relaunches the app.

**The relaunched app takes `instance.lock`** only after the old process has ended, so two
copies never hold the library.

**A quit while an update is downloaded.** If the writer quits while Sparkle has an update
downloaded and waiting, Sparkle installs it when the app ends; Sparkle's documentation
says it "will always attempt to install the update when the app terminates". The quit
runs `cmd-q`'s own routine first. There is no relaunch.

**The Rust check never installs.**

### 4.6 After an update

The first launch of a version newer than the last one this Mac ran
(`InnerWordLastRunVersion`) shows a note: "Updated to Inner Word 0.13.0." Its button
**What's New** is also the command "What's new in Inner Word". The Agents panel offers
the skill's update by itself (2.4).

### 4.7 Where it cannot install

Before it offers **Install…**, the Sparkle engine looks at where the app is. In two cases
Sparkle would install nothing and say nothing:

- the app is on a read-only volume (`statfs`, `MNT_RDONLY`): it runs from the disk image;
- the app is translocated (its path is under `/AppTranslocation/`).

In those cases the note says "Inner Word is running from the disk image. Drag it to
Applications and open it from there, and it will update itself." Its button is
**Download…** for the rest of that launch.

A folder the writer cannot write to is Sparkle's case: Sparkle asks for an administrator's
password itself.

### 4.8 The Mac's settings

**macOS** uses the user defaults of `app.innerword.InnerWord`:

- Sparkle's own keys: `SUEnableAutomaticChecks`, `SULastCheckTime`, `SUSkippedVersion`,
  and the others it keeps. `SUEnableAutomaticChecks` is the answer; while it is absent,
  the question has not been answered.
- The app's keys: `InnerWordUpdatesLaunches` (the count that finds the second launch)
  and `InnerWordLastRunVersion`.

The Rust check on macOS uses Sparkle's key names for the answer and the last look, so a
Mac that moves from macOS 11 to 12 keeps its answer. In code this is
`innerword_update::Stored`, which the app reads and writes through `MachineSettings`.

**Linux** uses `$XDG_CONFIG_HOME/inner-word/updates.json` (by default
`~/.config/inner-word/updates.json`).

**Windows** uses `%APPDATA%\Inner Word\updates.json`.

## 5. macOS 12 and later: Sparkle

### 5.1 The version

- **Sparkle 2.11.x.** 2.11.0 came out on 2026-12-13, with security fixes for package-based
  updates and sandboxed apps. Sparkle 2.10 raised the floor from macOS 10.13 to 12.
- **Pinned.** `bundle.sh` names the version and the SHA-256 of its release archive. An
  upgrade is a commit that changes both, and it is rehearsed (section 11).
- **Older macOS** gets the Rust check (3.3).

### 5.2 In the bundle, loaded at runtime

**What `bundle.sh` does.**

- It downloads the pinned archive once into `target/sparkle/<version>/` and checks its
  SHA-256. The archive is never committed: the repository holds no binary files.
- It copies `Sparkle.framework` into `Contents/Frameworks/` with `ditto`, which keeps the
  symlinks.
- It removes the framework's `XPCServices`, which only sandboxed apps need. This app has
  no sandbox.
- The archive's `bin/` folder (`generate_keys`, `sign_update`) is what the release script
  uses.

**What the app does (`updates/sparkle.rs`).** It loads Sparkle only when all of these
hold:

- macOS is at least `InnerWordSparkleMinimumSystemVersion`;
- the build has a feed address and a key in `Info.plist`.

Then:

1. `NSBundle bundleWithPath:` on `Contents/Frameworks/Sparkle.framework`, then `load`.
2. `NSClassFromString(@"SPUStandardUpdaterController")`.
3. A delegate object of a class declared at runtime, with `objc::declare::ClassDecl`, as
   `pinch.rs`'s stand-in event is. It answers the methods of `SPUUpdaterDelegate` and
   `SPUStandardUserDriverDelegate` in 5.4.
4. `initWithStartingUpdater:YES updaterDelegate:userDriverDelegate:`.

Any failure gives the Rust check instead, with a line on stderr.

**Callbacks only post.** Every call from AppKit's side posts to a channel that a task of
the workspace reads, as pages' callbacks do. The block Sparkle hands over to postpone the
relaunch is copied, kept, and invoked on the main thread with `block` 0.1. The app
already depends on that version.

**The hardened runtime needs no exception.** Library validation accepts a framework
signed by the same team. The comment at `scripts/bundle.sh:366` ("no foreign libraries
loaded") changes to say why.

### 5.3 `Info.plist`

| Key | Value | Why |
|---|---|---|
| `SUFeedURL` | the flavour's feed, written by `bundle.sh` from `ARCH_LABEL` | 3.3, and the Rust check reads it too |
| `SUPublicEDKey` | the public key, in `packaging/Info.plist` | 9.1 |
| `SUVerifyUpdateBeforeExtraction` | YES | checks the signature before anything is unpacked (Sparkle 2.7.3) |
| `SURequireSignedFeed` | YES | the feed itself is signed (Sparkle 2.9; needs the row above) |
| `SUAllowsPackageUpdates` | NO | updates are disk images, never installer packages; 2.11's fix was about packages |
| `SUAllowsAutomaticUpdates` | NO | no automatic install in this version (4.4) |
| `SUEnableSystemProfiling` | NO | also the default: nothing about the Mac is sent |
| `SUScheduledCheckInterval` | 86400 | once a day |
| `SUEnableAutomaticChecks` | not set | with it set, Sparkle never asks the delegate, and the answer is the writer's (4.1) |
| `InnerWordSparkleMinimumSystemVersion` | read from the framework by `bundle.sh` | 3.3 |

`SUFeedURL` and `SUPublicEDKey` are in every bundled build, ad hoc too: the Rust check
reads the feed and checks its signature. The other `SU` keys matter only where Sparkle is
embedded.

### 5.4 The delegate

| Method | What the app does |
|---|---|
| `updaterShouldPromptForPermissionToCheckForUpdates:` | NO: the app asks (4.1) |
| `supportsGentleScheduledUpdateReminders` and the three gentle-reminder methods | the note and the status bar item (4.3) |
| `updater:shouldPostponeRelaunchForUpdate:untilInvokingBlock:` | YES, then `End::InstallUpdate`, then the block (4.5) |
| `updater:willInstallUpdateOnQuit:immediateInstallationBlock:` | NO. It is called only for updates downloaded automatically, which are off. |

### 5.5 `scripts/bundle.sh`

1. **Fetch and check** the pinned archive (5.2).
2. **In a Developer ID build only**, copy the framework and remove its `XPCServices`.
3. **Sign from the inside out**, each with the Developer ID, the hardened runtime and a
   timestamp: `Sparkle.framework/Versions/B/Autoupdate`, then
   `Sparkle.framework/Versions/B/Updater.app`, then the framework. Never sign with
   `--deep`. Then sign the tool and the app, as today.
4. **Write the `Info.plist` keys** of 5.3.
5. **Check:**
   - `codesign --verify --deep --strict`, as today;
   - every nested item's `TeamIdentifier` is `679U5BD77D`;
   - the framework's minimum is never checked against the app's 10.15.7 (the slice check
     at `:329` leaves it out).
6. **Smoke test.** It runs the scripted step `updates:probe` (section 11), and fails
   unless Sparkle loads with the feed and the key.

The disk image grows by the size of the framework, measured in stage 3.

### 5.6 Licence

Sparkle is MIT-licensed, with the notices of the parts it bundles.

- `cargo-about` makes `THIRD-PARTY-LICENSES.txt` from crates only, so `bundle.sh` appends
  Sparkle's licence file to it.
- The licence goes onto the disk image with the rest.

## 6. The Rust check

It serves older macOS, builds signed ad hoc, and Linux and Windows until each has its
installer.

### 6.1 Reading the feed

- **Which feed.** The same appcast file Sparkle reads: one file per flavour.
- **Which items.** Items whose enclosure names another `sparkle:os` are left out.
  `sparkle:version` is compared, as dotted numbers, with the running `CFBundleVersion`.
  `sparkle:minimumSystemVersion` is compared with this Mac's version.
- **The signature.** It comes at the end of the feed, in the form Sparkle reads for
  `SURequireSignedFeed`:
  - a comment that begins `<!-- sparkle-signatures:`;
  - inside it, the lines `edSignature: <base64>` and `length: <n>`;
  - the signature covers every byte before that comment.

  It is checked with the build's public key. **A feed that is unsigned, or signed wrongly,
  tells the writer nothing.** It writes a line on stderr, and the settings row says the
  feed could not be read.

### 6.2 Fetching

- **The program.** `/usr/bin/curl` on macOS. On Linux and Windows, the program is chosen
  with each port.
- **Fixed arguments:**
  - `--proto =https`;
  - the feed's address and nothing else;
  - `--max-time 30`;
  - `--max-filesize` of 1 MB;
  - `-A "Inner Word/<version>"`;
  - no cookies and no other header.
- **Never on the main thread.**
- This is not `innerword-page`'s fetcher. That one is made for pages: public addresses, a
  whole page's pieces.

### 6.3 What it does when a version is out

It shows the note of 4.3 with **Download…**, which opens the download page.

**That address is fixed in the code, never taken from the feed.** It is `releases/latest`
of the GitHub repository, as the site's links are. So a forged feed could at most claim a
version that is not out, and its signature stops even that.

## 7. Linux, next

**How Inner Word is packaged for Linux decides this.** The port decides the packaging.
The rule is that the updater belongs to the package, not to the code.

**A manager that updates the app.**

- These are Flatpak on Flathub, a Snap, a distribution's package, or an apt or dnf
  repository of ours.
- The build has no feed address. Its sentence, `INNER_WORD_UPDATE_EXPLANATION`, is set
  when it is built, as Zed's `ZED_UPDATE_EXPLANATION` is, and is the one line of Settings
  > Updates.
- Snaps and Flatpaks are installed read-only, and snapd refreshes four times a day by
  default.
- Flathub's documentation, as read on 2026-12-22, has no rule against an app that updates
  itself. But such an app cannot write its own files there.
- A Flatpak can ask for its own update through the portal
  `org.freedesktop.portal.Flatpak.CreateUpdateMonitor` (Flatpak 1.5.0 and later). That is
  an engine for later.

**A download from innerword.io.** This is an AppImage (one file, whose path is
`$APPIMAGE`), or a folder. Zed installs a folder: its script unpacks a tarball into
`~/.local/zed.app` and links `~/.local/bin/zed` to it.

1. **First, the Rust check**, as soon as the port ships, with feeds `linux-x86_64.xml`
   and `linux-aarch64.xml`.
2. **Then an installer of ours**, in `innerword-update`:
   1. Download the enclosure.
   2. Check its length and its Ed25519 signature with the same key.
   3. Unpack it beside the installed copy.
   4. After the app has quit (`End::InstallUpdate`), swap it in:
      - **An AppImage:** a rename over `$APPIMAGE` in the same folder. The old file stays
        open to the processes that use it, so an agent's server keeps running.
      - **A folder:** a swap with `renameat2(RENAME_EXCHANGE)`, Linux's counterpart of the
        `renamex_np(RENAME_SWAP)` the store already uses for the library's folder. A
        child, `innerword __install-update`, waits for the app's pid to end, swaps, and
        relaunches. gpui's `App::restart` waits for the pid the same way.

AppImage's own updater (zsync, AppImageUpdate) is not used: it brings no signature of
ours, and it needs a second feed.

**The tool's path must stay the same across updates (2.2), so the port must decide where
the tool lives.** An AppImage is mounted at a new path at every launch, so an agent cannot
call the tool inside it. The tool needs a stable place: a link in `~/.local/bin` that the
app makes, or the AppImage itself, called with the tool's arguments.

## 8. Windows, later

Two ways, decided with the port. **Both read the feed and the key of section 9 as they
are.**

A Windows item says `sparkle:os="windows-x64"` or `"windows-arm64"`. WinSparkle counts an
enclosure without the attribute as Windows, and Sparkle counts one as macOS. So **every
item of every feed names its OS**, macOS items included.

**WinSparkle 0.9.4.** MIT, x64 and arm64 builds. It has read Ed25519 since 0.9.0, and its
documentation says Sparkle's key files are compatible.

| What | How it works |
|---|---|
| From Rust | A C library, through our own FFI: no Rust binding exists. |
| What it installs | It runs the downloaded installer, an `.exe` or `.msi` with `sparkle:installerArguments`, or hands the file to the app (`win_sparkle_set_user_run_installer_callback`). |
| Quitting | It asks whether the app may quit and asks it to quit through callbacks on another thread (`win_sparkle_set_can_shutdown_callback`, `win_sparkle_set_shutdown_request_callback`). These map onto `End::InstallUpdate`. |
| Its windows | It has its own dialogs, and its own permission prompt at the second launch. Its settings are in the registry, or with the app's own storage through `win_sparkle_set_config_methods`. |
| A quiet check | None: its check "without UI" still shows its "update available" window. So the note of 4.3 cannot stand in for that window. |

**An installer of ours (the lean).** It reuses the Linux installer's download and check,
plus Zed's way around a running program that Windows locks:

1. The installer stages the new files.
2. After the app quits, a small helper releases what holds the files (the Restart
   Manager, `RmGetList` and `RmShutdown`).
3. The helper moves the old files aside and the new ones in, rolls back on failure, and
   relaunches the app.

The interface of section 4 stays as it is.

**Either way, agents' servers hold `innerword.exe` (2.9).**

- `RmShutdown` would end those servers under their agents.
- The better layout installs each version in a folder of its own, with a small fixed
  launcher at the stable path that starts the current version. That is Squirrel's and
  Velopack's layout. A running server then never blocks an update.

This is designed with the port, as is the Authenticode signing of the installer and the
executables (a certificate or a signing service).

## 9. Publishing a release

### 9.1 The key

1. **Made once, by the person who releases, on their own Mac.** Sparkle's `generate_keys` (from
   the pinned archive's `bin/`) makes an Ed25519 key pair and keeps the private key in
   the login keychain. Inner Word's was made under the account name `innerword`
   (`generate_keys --account innerword`), so **every command that uses it is given
   `--account innerword`**: without it Sparkle's tools look for the account `ed25519`, which
   is another key or none.
2. **The public key.** `generate_keys` prints it. It goes into `packaging/Info.plist` as
   `SUPublicEDKey`, and later into the Linux and Windows builds.
3. **The backup.** `generate_keys --account innerword -x <file>` exports the private key.
   Keep it offline and encrypted, apart from the Mac.

**Who holds it** (decided on 2026-12-23): the person who releases, who also holds the
Developer ID and notarises. The first plan gave the two to two people, so that neither
could ship an update alone. With one person holding both, one person can. What keeps the
key safe instead:

- the private key stays in that Mac's login keychain, and its only other copy is the
  encrypted offline backup;
- it never goes into the repository, and not into a CI secret before that is decided
  again (9.6);
- the backup is what lets a second person take the key over later, without a new key.

The key and the Developer ID are two separate locks, and Sparkle checks both:

- the update's Ed25519 signature against `SUPublicEDKey`;
- the update's Apple signature against the installed app's.

Never change both at once: a Mac whose installed app knows neither the new key nor the new Developer
ID cannot be updated.

**A lost key** means updates for the installed apps can no longer be signed with it. **A
leaked key** means a new key, and a release that carries it.

### 9.2 The feeds

`site/updates/macos-universal.xml` and `site/updates/macos-arm64.xml`. Each is an appcast
holding the newest five items. Each item has:

- a title and a `pubDate`;
- `sparkle:version` and `sparkle:shortVersionString`, both the crate's version;
- `sparkle:minimumSystemVersion`, the `LSMinimumSystemVersion` of `packaging/Info.plist`;
- `<description sparkle:format="markdown">`, holding the CHANGELOG section that
  `release.yml` already extracts. Markdown notes need Sparkle 2.9 on macOS 12, which is
  exactly where Sparkle runs.
- an enclosure, with:
  - the GitHub release asset's address;
  - the file's length;
  - `type="application/octet-stream"`;
  - `sparkle:os="macos"`;
  - `sparkle:edSignature`.

Each feed is signed at its end by `sign_update` (6.1). `site.yml` deploys the feeds with
the rest of `site/`.

### 9.3 `scripts/release-feed.sh <version>`

Not written yet (stage 2). Until it is, the person who releases does its steps by hand, in
this order, and step 4 is the check that nothing went wrong.

It runs locally, on the Mac that holds the key: the releasing person's. It needs neither the
Developer ID nor the notary profile.

1. **Check the images.** It downloads both disk images of the published GitHub release
   (`gh release download`) into a temporary folder. It checks them against the release's
   `SHA256SUMS`, with `stapler validate`, and with `spctl` (notarised, and from team
   `679U5BD77D`). So a feed signs exactly what writers download, and only an image that
   the Developer ID signed.
2. **Sign each image** with `sign_update --account innerword` (9.1), which gives
   `edSignature` and `length`.
3. **Write the feeds.** It adds the item at the top of each feed, keeps the last five
   items, and signs each feed.
4. **Read them back.** It runs `CARGO_TARGET_DIR=target-pure cargo test -p
   innerword-update published`. The test reads every `site/updates/*.xml` and checks its signature with
   the key in `packaging/Info.plist`. A feed edited by hand fails it.
5. **Stop.** It leaves the change for the user to commit and push. The push to main
   deploys it, and that is the release for everyone.

`--staging` writes `site/updates/staging/…` instead, for the rehearsal (section 11).

### 9.4 The order of a release

1. Tag the version. `release.yml` makes the draft.
2. The person who releases runs `bundle.sh` for both flavours, notarised, on their Mac,
   from the tagged commit. From stage 3 on, that `bundle.sh` also embeds and signs
   Sparkle.
3. Replace the draft's images with the notarised ones (and their `SHA256SUMS`), and
   publish the release.
4. Use the release for a day.
5. On the Mac that holds the key, run `release-feed.sh`, commit, and push.

**Never replace an image that a published feed names.** Its signature would no longer
match, and Sparkle refuses it. 0.12.1's images were replaced after the release; with a
feed, a fix has to be a new version.

### 9.4a What the person who releases keeps doing

- **Every release is signed with the same Developer ID team, `679U5BD77D`.** Sparkle
  compares the update's Apple signature with the installed app's (9.1). A renewed
  certificate of the same team is fine. Another team is a decision to make together,
  never at the same time as a change of the update key.
- **They build from the tagged commit with the repository's `bundle.sh`.** From stage 3
  on, that script fetches the pinned Sparkle, checks its SHA-256, and signs it with the
  Developer ID (5.5).
- **They hand over the images once.** Once a feed names them they are never rebuilt or
  notarised again: a fix is a new version.

### 9.5 Taking an update back

- **Remove the item from the feed, and push.** Macs that installed it keep it. The
  version before stays on GitHub.
- **Sparkle never installs an older version**, so a bad release is fixed by a newer one.
- **A phased rollout** is available per item (`sparkle:phasedRolloutInterval`: seven
  groups, spread over time). It is not used at first; it can be chosen per release.

### 9.6 Local now, CI later

Signing the feeds and notarising stay on the Mac of the person who releases; the runner
has neither. When Linux and Windows images come from CI, there
are two ways:

- that Mac downloads them, checks them against `SHA256SUMS`, and signs
  their items too;
- or the private key goes into a CI secret: `sign_update --ed-key-file -` reads it from
  standard input, and `generate_appcast` has the same option.

That choice is the user's, when the time comes.

## 10. The words: README, SECURITY.md, the site, CLAUDE.md

- **`README.md`, "Privacy and network".** "No update check" goes. A new item, worded in
  stage 1, says:
  - if you agree when Inner Word asks, or in Settings > Updates, it fetches a small file
    from innerword.io once a day to see whether a newer version is out;
  - the request carries the version you have;
  - a new version is downloaded from GitHub and installed only when you say so;
  - checking by hand works either way.

  The third point waits for stage 3. While only stage 1 is out, the README, the disk image's
  read-me and `SECURITY.md` say that the app tells, that it opens the page of the release and
  that the writer installs it, and nothing of an update's own signature being checked.
- **`SECURITY.md:55` is rewritten.** It says that releases are signed with the Developer
  ID and notarised, and that updates and their feed are signed with Ed25519. Two things
  come into scope: a way to make the app install something that is not signed with the
  key, and a way to make it read another feed.
- **The disk image's `Read Me First.txt`** gets one line: the app updates itself once
  agreed.
- **`CLAUDE.md`** gets a section "Updates", a row for `innerword-update` in the table of
  crates, the crate in the `target-pure` list, and its "Checked by hand only" list.

## 11. Tests, scripted runs, and what only a person can check

### Tests of `innerword-update` (`target-pure`)

- **Feeds:** Sparkle's own sample appcasts, ours, items for another OS, no newer item,
  and a malformed feed, which gets a sentence.
- **Versions**, and **the choice by OS version**.
- **Signatures**, with a key made in the test:
  - a good feed;
  - one byte changed;
  - a feed signed by another key;
  - an unsigned feed.
- **The schedule**, on a test clock.
- **`Curl`**, against a server on 127.0.0.1 (as `innerword-page`'s tests do), with a
  timeout and an answer that is too large.
- **The published feeds:** every `site/updates/*.xml` is read and checked with the key
  in `packaging/Info.plist` (9.3).

### The app (`tests/suite/updates.rs`, in the one integration binary)

On the fake engine:

- **The question** comes at the second launch and never again. It is answered with the
  keyboard and with the pointer.
- **Without an engine** there is none of it. A test without one, and a scripted run,
  have no command, a greyed menu item and no settings section.
- **The note, the status bar item and its menu** with the pointer, and the commands with
  and without a version found.
- **Settings > Updates.**
- **`End::InstallUpdate` saves before the fake's go-ahead.** It saves:
  - a whiteboard that holds a gesture it has not posted (the boards' lever
    `draw_unposted`);
  - an open description popover;
  - unsaved text.
- **The menu bar item.**
- **A build without a feed** but with a sentence.

### Sparkle's glue

`updates:probe` loads the framework in the bundled app, as part of `bundle.sh`'s smoke
test. It asks the runtime for every class and selector the glue sends
(`respondsToSelector:`), as `check_selectors` does for printing.

The x86_64 half is read, not run, as `pinch.rs`'s is.

### Scripted runs

- **`state`** gains `updates=[engine=sparkle|check|fake|none asked=yes|no
  automatic=on|off last=<when>|never found=<version>|none]`.
- **`updates:probe`** works in a bundled build. It loads Sparkle without starting it and
  says its version, the feed, the key, the floor, and whether every selector answers.
- **`updates:check`** is a look by hand. It needs `INNER_WORD_UPDATE_FEED`, in a debug
  build.

### By hand only: the rehearsal

Two notarised builds point at a staging feed (`bundle.sh --feed staging`). Install build
A in `/Applications`, publish build B on the staging feed, and check:

1. The question.
2. Check for Updates… with the keyboard and the pointer.
3. The note, the status bar item, and Sparkle's window with its notes, from the keyboard.
4. Install, with a whiteboard in the middle of a gesture and unsaved text.
5. The relaunch: the library, the "Updated to" note, and the offer to update the skill.
6. An agent's MCP server across the update.
7. The app run from the disk image (4.7).
8. A standard user account: the administrator's password.
9. An Intel Mac.
10. A Mac on macOS 11, which gets the Rust check. This also shows whether Gatekeeper
    minds a framework built for macOS 12 inside a 10.15.7 app.

## 12. Stages

**Stage 1. The core and the Rust check, on every macOS.**

- `innerword-update`.
- In the app: `updates.rs`, `updates/defaults.rs`, `updates/fake.rs` and
  `workspace/updates.rs`: the question, the note, the status bar item, the commands, the
  menu bar item and Settings > Updates.
- `bundle.sh` writes `SUFeedURL` per flavour, and `SUPublicEDKey`.
- `site/updates/` with the current version's items.
- The README, `SECURITY.md` and `CLAUDE.md`.

The feed's signature needs the key, so the key step (9.1) comes first. It takes a
few minutes.

**Stage 2. Publishing.**

- `release-feed.sh` and the feeds test.
- The order of a release, written down beside the release workflow.

**Stage 3. Sparkle on macOS 12 and later.**

- `bundle.sh`: fetch, embed, sign, check, probe.
- `updates/sparkle.rs`, and Sparkle's half of `End::InstallUpdate`.
- The rehearsal of section 11.

**Stage 1 ships alone, in 0.13.1.** The plan was one release with all three, which writers
install by hand once and after which Sparkle installs. Stage 1 can stand alone: Macs on
0.13.1 are told about the next version and download it, the one with stage 3 among them.
Of stage 2 the first release does what it cannot do without, by hand: the key (9.1), the
two feeds (9.2) and the check of what is published (`innerword-update`'s test `published`).

**Later:**

- Linux, with its port: the Rust check at once, then the installer of section 7.
- Windows, with its port: section 8.

## 13. Risks

1. **GPUI and Sparkle's quit event.** Sparkle's helper ends the app with an Apple quit
   event. If GPUI's `applicationShouldTerminate:` cancels or delays it, Sparkle tries
   again (`retryTerminatingApplication` of its user driver). Stage 3 checks this in the
   rehearsal. The fallback is `cx.quit()` right after the block is invoked.
2. **Objective-C from Rust.** A delegate class declared at runtime, blocks kept and
   invoked, and the x86_64 half read, not run. `pinch.rs` is the precedent for each.
3. **A framework for macOS 12 inside a 10.15.7 app.** It is never loaded there.
   Gatekeeper's look at the whole bundle on 10.15 and 11 is checked in the rehearsal.
4. **A bad release reaches everyone faster.** Against that:
   - the feed is the switch, and is pushed a day after the release;
   - a phased rollout is available;
   - the lazy schema steps keep the library readable by the version before.
5. **The key, lost or leaked** (9.1).
6. **Privacy.** innerword.io's host sees, once a day, the internet address, the app version
   and the flavour (the feed's name) of every Mac that agreed. The README says so.
7. **innerword.io is down.** No note appears. "Check for Updates…" says it could not
   reach it.
8. **Sparkle raises its floor again.** The floor is read from the framework (3.3). An
   upgrade of the pinned version is a decision, with its rehearsal.
9. **A child's output read by an older server** (2.4).

## 14. Not in this version

- Automatic download and install. Sparkle can do it (`SUAllowsAutomaticUpdates`, and a
  second switch); later.
- A beta channel. Sparkle has channels.
- Delta updates.
- A phased rollout by default.
- An update from inside a Flatpak (the portal).
- The Linux and Windows installers.
- Going back to an older version from the app.
- Restarting agents' MCP servers: their agents restart them.

## 15. As built: stage 1

Stage 1 was built on the branch `auto-update` from 0.13.0 (pull request #2) and ships in
0.13.1. Where the build went its own
way, and why:

- **The menu bar item is absent without an engine, not greyed (4.3).** Every item of the
  menu bar is a command of the palette (`tests/suite/mouse.rs`,
  `the_menu_bar_is_the_map_of_the_app`), and the updater's commands are listed only in a
  run that has an updater. So installing an engine shows the category "Updates"
  (`commands::set_category_hidden`) and puts Inner Word > Check for Updates… after About
  (`menus::set_updates_shown`, `menus::installed_menus`). Taking the engine away hides both
  again.
- **The commands have a category of their own, "Updates" (4.3)**, not the app's, so that
  they are hidden and shown as one. They are still "Anywhere" in the list of shortcuts,
  without keys: three rows while the run has an updater, and three entries in the
  shortcuts file always (the file holds every command). With every part of the app shown
  the list has 461 rows; without the assistant 430; without the updater too 427. The file
  has 443 entries.
- **"The version" is not a row of its own (4.4).** The row "Check now" says it, with the
  last look: "You have Inner Word 0.13.0. Checked Today 09:12: it is the newest.", "…:
  Inner Word 0.14.0 is out.", "Could not check Today 09:12: <why>.", "Not checked yet."
  (`workspace::last_look_sentence`).
- **A debug build has the section when it is given a local feed (4.4)**:
  `INNER_WORD_UPDATE_FEED` (a `file:` or `http://127.0.0.1` address) and
  `INNER_WORD_UPDATE_KEY` (the public key in base64), its settings in memory
  (`updates::use_local_feed`), for scripted runs. Without them a debug build has no
  updater. An `https` address in a debug build is refused by the fetch ("only a file:
  address or http://127.0.0.1 is looked at in this run.").
- **The question over another dialog is not asked (4.1)**: the next launch asks again. So
  it does when the dialog went without an answer. A click outside closes it through the
  modal layer without an event of the dialog's, so the layer says when it was the writer
  who closed what is open (`innerword_ui::DismissedByUser`). Until the review of 0.13.1
  every closing was a no for good, also `cmd-p` or `cmd-n` pressed while it was up.
- **A look that failed counts for the day too**: the schedule does not look again within
  it. Only a look that succeeded is kept as the last look (`SULastCheckTime`). A time in
  the future (the clock was set back since) counts as none, the kept look and the last try
  each by itself, and two scheduled looks are never less than an hour apart
  (`schedule::wait_before_look`, `LEAST_BETWEEN`). A wait is made in steps of an hour,
  because a timer stands still while the Mac sleeps (`schedule::still_to_wait`).
- **What the feed's reader takes and leaves (9.2).** Copies of a version read our feeds for
  as long as they are installed, so the reader follows Sparkle where a feed of ours may one
  day go: an item with a `sparkle:channel` is offered to nobody (a beta channel would need
  it), one whose `sparkle:maximumSystemVersion` is older than the Mac's is not offered, one
  with a page and no file is told of (`sparkle:informationalUpdate`), and a file's length
  that is no number hides nothing, because stage 1 downloads nothing. The test of the
  published feeds is stricter than the reader (`published.rs`, `faults`): no item left
  out, a length, a signature, `sparkle:os`, and the file of this version and this build.
- **A run that opens no library is no launch (4.1, 4.3)**: the window that says another copy
  has it counts nothing and does not use up "Updated to …" (`UpdateEngine::launched`,
  called when the workspace opens). What the Mac keeps is read again before one thing of it
  is changed, so two running copies do not write over each other's answer.
- **`End::InstallUpdate` is stage 3's.** Stage 1 installs nothing.
- **Who holds the update key (9.1)** was decided after stage 1 was built: the person who
  releases, who also holds the Developer ID. The first plan split the two between two people.
- **The words of the request name the download too (4.1, 4.4).** The feed's address says
  whether a copy is the universal or the arm64 one, so the question, the settings row and
  the README say "which version and which download you have" where they said that nothing
  about the Mac is sent.
- **Done while 0.13.1 was prepared, after the pull request:** `SUPublicEDKey` in
  `packaging/Info.plist` (`bundle.sh` writes `SUFeedURL` only when it is there, and says
  "Updates: none in this build" otherwise) and `THIRD-PARTY-LICENSES.txt` made again with
  cargo-about for the crates `innerword-update` brought in (`ed25519-dalek` and its
  dependencies).
- **Done after the disk images of 0.13.1 are published:** `site/updates/`, because a feed
  holds the length and the signature of the published image. Until the feeds are on
  innerword.io a look by hand says "Could not look for a new version", and a scheduled one
  says nothing.
- **Checked:** the tests of `innerword-update` (48, among them a feed signed by Sparkle's
  own `sign_update` 2.11.1), `tests/suite/updates.rs` (17) and the whole suite of the app; scripted runs of the debug app against feeds signed with a
  throwaway key: a newer version found, the newest, a feed changed after signing
  (refused: "the signature does not match: it was not made with the key for updates."),
  an address on the web (refused), and the menu bar item in AppKit's own menu.
