(() => {
  const root = document.documentElement;
  const sidebarKey = "shinchoku-sidebar-destination";

  try {
    const destination = sessionStorage.getItem(sidebarKey);
    sessionStorage.removeItem(sidebarKey);
    if (destination === location.pathname + location.search) {
      root.dataset.restoreSidebar = "";
    }
  } catch {
    // The sidebar still responds to hover when storage is unavailable.
  }

  function pointerMoved(event) {
    if (event.pointerType === "touch") return;
    delete root.dataset.restoreSidebar;
    root.dataset.sidebarReady = "";
    document.removeEventListener("pointermove", pointerMoved, true);
  }

  document.addEventListener("pointermove", pointerMoved, true);
  window.addEventListener("pageshow", ({ persisted }) => {
    if (persisted) delete root.dataset.restoreSidebar;
  });

  document.addEventListener("click", (event) => {
    if (event.button !== 0 || event.detail === 0 || event.ctrlKey ||
        event.altKey || event.metaKey || event.shiftKey) return;
    const link = event.target.closest(".sidebar a");
    if (!link || link.origin !== location.origin || link.href === location.href) return;
    try {
      sessionStorage.setItem(sidebarKey, link.pathname + link.search);
    } catch {
      // Navigation works without sidebar restoration.
    }
  });

  const deleteSelector = "[data-confirm-delete]";
  let armedDelete = null;
  let deleteTimer;

  function resetDelete() {
    if (!armedDelete) return;
    window.clearTimeout(deleteTimer);
    delete armedDelete.dataset.armed;
    armedDelete.setAttribute("aria-label", "Delete entry");
    armedDelete.title = "Delete entry";
    armedDelete = null;
  }

  document.addEventListener("DOMContentLoaded", () => {
    document.querySelectorAll(deleteSelector).forEach((button) => { button.hidden = false; });
  });

  window.addEventListener("pageshow", ({ persisted }) => {
    if (!persisted) return;
    resetDelete();
    document.querySelectorAll(deleteSelector).forEach((button) => { button.disabled = false; });
  });

  document.addEventListener("pointerdown", (event) => {
    if (event.target.closest(deleteSelector) !== armedDelete) resetDelete();
  });
  document.addEventListener("focusin", (event) => {
    if (event.target !== armedDelete) resetDelete();
  });
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape") resetDelete();
  });

  document.addEventListener("submit", (event) => {
    const button = event.submitter;
    if (!button?.matches(deleteSelector)) return;
    if (button === armedDelete) {
      resetDelete();
      button.disabled = true;
      return;
    }

    event.preventDefault();
    resetDelete();
    armedDelete = button;
    button.dataset.armed = "";
    button.setAttribute("aria-label", "Confirm deletion");
    button.title = "Click again to permanently delete this entry";
    deleteTimer = window.setTimeout(resetDelete, 5000);
  });

  document.addEventListener("change", (event) => {
    if (!(event.target instanceof HTMLSelectElement)) return;
    const form = event.target.form;
    if (form?.hasAttribute("data-auto-submit")) form.requestSubmit();
  });
})();
