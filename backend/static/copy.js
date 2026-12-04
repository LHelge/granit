// Copy buttons: a <button data-copy="ID" hidden> copies the text of the
// element with that id to the clipboard. The buttons start hidden, since
// they do nothing without this script, and are shown once it runs; the
// listeners sit on the document, so buttons that htmx swaps in work too.
// Loaded as a file because the Content-Security-Policy allows no inline
// script.
(function () {
    "use strict";

    function reveal() {
        document.querySelectorAll("button[data-copy][hidden]").forEach(function (button) {
            button.hidden = false;
        });
    }

    function selectText(element) {
        var selection = window.getSelection();
        selection.removeAllRanges();
        var range = document.createRange();
        range.selectNodeContents(element);
        selection.addRange(range);
    }

    function report(button, text) {
        var label = button.dataset.label || button.textContent;
        button.dataset.label = label;
        button.textContent = text;
        window.setTimeout(function () {
            button.textContent = label;
        }, 2000);
    }

    document.addEventListener("click", function (event) {
        var button = event.target.closest("button[data-copy]");
        if (!button) {
            return;
        }
        var source = document.getElementById(button.dataset.copy);
        if (!source) {
            return;
        }
        var text = source.textContent.trim();
        if (navigator.clipboard && window.isSecureContext) {
            navigator.clipboard.writeText(text).then(
                function () {
                    report(button, "Copied");
                },
                function () {
                    selectText(source);
                    report(button, "Selected: copy it");
                }
            );
        } else {
            selectText(source);
            report(button, "Selected: copy it");
        }
    });

    document.addEventListener("DOMContentLoaded", reveal);
    document.addEventListener("htmx:after:swap", reveal);
})();
