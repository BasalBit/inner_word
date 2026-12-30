// Runs before the module, written for any WebKit: a WebKit that cannot run the reader says
// so instead of showing an empty page. main.js sets innerwordBookStarted once it runs.
(function () {
  var told = false;
  function tell() {
    if (told || window.innerwordBookStarted) return;
    told = true;
    var message = "This Mac's WebKit is too old to show books. A newer macOS or Safari brings a newer one.";
    document.getElementById("stage").textContent = message;
    try {
      window.webkit.messageHandlers.innerwordBook.postMessage(
        JSON.stringify({ v: 1, kind: "error", code: "old_webkit", message: message })
      );
    } catch (error) {
      // Outside the app there is nobody to tell.
    }
  }
  window.addEventListener("load", function () {
    // The module has run by the time the page has loaded, or it could not be read.
    setTimeout(tell, 0);
  });
})();
