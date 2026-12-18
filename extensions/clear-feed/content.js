// Clear Feed hides sponsored and suggested Facebook posts in the browser.
// It does not collect data and it does not make network requests.
(function () {
  const phrase = /sponsored|suggested for you/i;
  function hide(node) {
    if (!node || node.nodeType !== 1) return;
    const text = (node.innerText || "").replace(/\s+/g, " ").slice(0, 700);
    if (phrase.test(text)) {
      node.style.setProperty("display", "none", "important");
    }
  }
  function sweep() {
    document.querySelectorAll('[role="article"]').forEach(hide);
    document.querySelectorAll("[aria-label]").forEach((node) => {
      const label = node.getAttribute("aria-label") || "";
      if (phrase.test(label)) hide(node);
    });
  }
  sweep();
  const observer = new MutationObserver(() => sweep());
  observer.observe(document.documentElement, { childList: true, subtree: true });
})();
