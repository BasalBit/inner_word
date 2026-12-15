// Inner Word landing page. No dependencies, no requests of its own.
// The release is named in ONE place: the data-version attribute on <html> (with the
// repository and the sizes of the two disk images beside it). Everything below is built
// from it. Without this script the download links lead to the releases page.
(function () {
  "use strict";
  var root = document.documentElement;
  root.classList.add("js");

  var version = root.getAttribute("data-version");
  var repo = root.getAttribute("data-repo");

  // Download links: <a data-dmg="universal|arm64">
  document.querySelectorAll("[data-dmg]").forEach(function (a) {
    var kind = a.getAttribute("data-dmg");
    a.href = repo + "/releases/download/v" + version + "/Inner-Word-" + version + "-" + kind + ".dmg";
  });
  document.querySelectorAll("[data-v]").forEach(function (el) { el.textContent = version; });
  document.querySelectorAll("[data-size]").forEach(function (el) {
    el.textContent = root.getAttribute("data-size-" + el.getAttribute("data-size")) || "";
  });

  // Follow the system until the reader chooses a theme. Preserve the phone
  // breakpoints on the Night sources when overriding the colour scheme.
  var theme = document.querySelector(".theme");
  var dark = window.matchMedia("(prefers-color-scheme: dark)");
  var nightSources = document.querySelectorAll('picture source[media*="prefers-color-scheme"]');
  var setNight = function (night) {
    root.classList.toggle("night", night);
    theme.setAttribute("aria-pressed", String(night));
    theme.title = night ? "Switch to Paper" : "Switch to Night";
  };
  var followSystem = function () { setNight(dark.matches); };
  followSystem();
  if (dark.addEventListener) dark.addEventListener("change", followSystem);
  nightSources.forEach(function (source) {
    source.dataset.night = source.media.replace(/(?: and )?\(prefers-color-scheme: dark\)/, "") || "all";
  });
  theme.addEventListener("click", function () {
    if (dark.removeEventListener) dark.removeEventListener("change", followSystem);
    var night = !root.classList.contains("night");
    setNight(night);
    nightSources.forEach(function (source) {
      source.media = night ? source.dataset.night : "not all";
    });
  });

  // Only share the preview area when the browser supports exclusive disclosures.
  var tour = document.querySelector(".tour");
  if ("name" in tour.querySelector("details")) tour.classList.add("enhanced");

  // Keep links to individual features (including the old chapter anchors) useful.
  var openSection = function () {
    var target = document.getElementById(location.hash.slice(1));
    var section = target && target.closest("details");
    if (!section) return;
    section.open = true;
    var beside = tour.contains(section) && tour.classList.contains("enhanced")
      && window.matchMedia("(min-width: 960px)").matches;
    (beside ? tour : section).scrollIntoView({ block: "start" });
  };
  openSection();
  window.addEventListener("hashchange", openSection);

  // After a download starts, show the first-launch steps: an unsigned app is blocked
  // the first time, and the reader should meet the steps before macOS's warning.
  var install = document.getElementById("install");
  var status = document.querySelector(".dl__status");
  document.querySelectorAll("[data-dmg]").forEach(function (a) {
    a.addEventListener("click", function () {
      if (a.getAttribute("href").charAt(0) === "#" || !install) return;
      setTimeout(function () {
        if (status) status.textContent = "When the download finishes, follow these steps to open Inner Word.";
        if (history.replaceState) history.replaceState(null, "", "#install");
        install.scrollIntoView({ block: "start" });
        install.focus({ preventScroll: true });
      }, 60);
    });
  });

  // On a phone or a tablet a disk image is of no use: the hero's button leads to the
  // download section, which says to open the page on a Mac.
  var heroGet = document.querySelector("[data-hero-get]");
  if (heroGet) {
    var label = heroGet.querySelector("[data-label]");
    var dmgHref = heroGet.href;
    var phone = window.matchMedia("(max-width: 600px), (pointer: coarse)");
    var place = function () {
      heroGet.href = phone.matches ? "#download" : dmgHref;
      if (label) label.textContent = phone.matches ? "Get it for your Mac" : "Download for macOS";
    };
    place();
    if (phone.addEventListener) phone.addEventListener("change", place);
  }

  // Copy buttons: a command (data-copy names its element) or this page's address.
  var copyText = function (button, text, idle) {
    var done = function (label) {
      button.textContent = label;
      setTimeout(function () { button.textContent = idle; }, 1600);
    };
    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(text).then(function () { done("Copied"); }, function () { done("Select it"); });
    } else {
      done("Select it");
    }
  };
  document.querySelectorAll("[data-copy]").forEach(function (button) {
    button.addEventListener("click", function () {
      copyText(button, document.getElementById(button.getAttribute("data-copy")).textContent, "Copy");
    });
  });
  document.querySelectorAll("[data-copy-url]").forEach(function (button) {
    button.addEventListener("click", function () {
      copyText(button, location.href.split("#")[0], "Copy link");
    });
  });
})();
