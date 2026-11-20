import { updateChart } from "/assets/aikyatchi.js";

const root = document.documentElement;
root.dataset.enhanced = "";
const desktop = matchMedia("(min-width: 761px)");
let sidebarHandoff;
try {
  if (localStorage.getItem("shinchoku-sidebar") === "collapsed") {
    root.dataset.sidebarCollapsed = "";
  }
} catch {
  // The sidebar works without storage.
}

try {
  const key = "shinchoku-sidebar-handoff";
  const handoff = JSON.parse(sessionStorage.getItem(key));
  sessionStorage.removeItem(key);
  if (handoff?.route === location.pathname + location.search && Date.now() - handoff.time < 10000) {
    if (handoff.expand && desktop.matches) {
      sidebarHandoff = handoff;
      root.dataset.sidebarHandoff = "";
    }
  }
} catch {
  // The sidebar still expands normally when session storage is unavailable.
}

function setupSidebar() {
  const toggle = document.querySelector(".sidebar-toggle");
  if (!toggle) return;
  const sidebar = document.getElementById("sidebar");
  const update = () => {
    const expanded = desktop.matches
      ? !("sidebarCollapsed" in root.dataset)
      : "sidebarOpen" in root.dataset;
    toggle.setAttribute("aria-expanded", String(expanded));
    if (expanded || desktop.matches) sidebar.removeAttribute("inert");
    else sidebar.setAttribute("inert", "");
  };
  const finishHandoff = () => {
    delete root.dataset.sidebarHandoff;
    sidebarHandoff = undefined;
  };
  if (sidebarHandoff) {
    document.addEventListener("pointermove", (event) => {
      if (sidebarHandoff && (event.clientX !== sidebarHandoff.x || event.clientY !== sidebarHandoff.y)) {
        finishHandoff();
      }
    });
    sidebar.addEventListener("pointerleave", finishHandoff);
    window.addEventListener("blur", finishHandoff);
    document.addEventListener("pointerout", (event) => {
      if (!event.relatedTarget) finishHandoff();
    });
  }
  requestAnimationFrame(() => requestAnimationFrame(() => { root.dataset.sidebarReady = ""; }));
  update();

  desktop.addEventListener("change", () => {
    delete root.dataset.sidebarOpen;
    update();
  });
  toggle.addEventListener("click", () => {
    if (desktop.matches) {
      finishHandoff();
      const collapsed = root.toggleAttribute("data-sidebar-collapsed");
      try {
        localStorage.setItem("shinchoku-sidebar", collapsed ? "collapsed" : "expanded");
      } catch {
        // The current selection still works.
      }
    } else {
      root.toggleAttribute("data-sidebar-open");
    }
    update();
    if ("sidebarOpen" in root.dataset) {
      (sidebar.querySelector('[aria-current="page"]') ?? sidebar.querySelector(".brand")).focus();
    }
  });
  document.addEventListener("click", (event) => {
    if (!("sidebarOpen" in root.dataset) || sidebar.contains(event.target) ||
        toggle.contains(event.target)) return;
    delete root.dataset.sidebarOpen;
    update();
  });
  document.addEventListener("keydown", (event) => {
    if (event.key !== "Escape" || !("sidebarOpen" in root.dataset)) return;
    delete root.dataset.sidebarOpen;
    update();
    toggle.focus();
  });
}

let navigationTimer;
document.addEventListener("click", (event) => {
  if (event.defaultPrevented || event.button !== 0 || event.ctrlKey || event.altKey ||
      event.metaKey || event.shiftKey) return;
  const link = event.target.closest(".sidebar a, [data-ak-nav] a");
  if (!link || link.origin !== location.origin || link.href === location.href ||
      link.target || link.hasAttribute("download")) return;

  try {
    sessionStorage.setItem("shinchoku-sidebar-handoff", JSON.stringify({
      route: link.pathname + link.search, time: Date.now(), x: event.clientX, y: event.clientY,
      expand: Boolean(event.detail && root.hasAttribute("data-sidebar-collapsed") &&
        link.closest(".sidebar")?.matches(":hover")),
    }));
  } catch {
    // Navigation still works without a handoff.
  }
  clearTimeout(navigationTimer);
  const main = document.querySelector("main.content, main.standalone");
  navigationTimer = setTimeout(() => main?.setAttribute("aria-busy", "true"), 240);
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

window.addEventListener("pageshow", ({ persisted }) => {
  clearTimeout(navigationTimer);
  document.querySelector("main.content[aria-busy], main.standalone[aria-busy]")?.removeAttribute("aria-busy");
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
  const participation = event.target.closest(".leaderboard-participation form");
  const filters = document.querySelector(".leaderboard-controls [data-live-filter]");
  if (participation && filters) {
    for (const field of ["period", "metric"]) {
      if (participation.elements[field] && filters.elements[field]) {
        participation.elements[field].value = filters.elements[field].value;
      }
    }
  }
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

let activeFilter;
let searchTimer;
let renderedSearch = location.search;

function revealSections() {
  const sections = document.querySelectorAll("[data-reveal-content] > :is(section, .insights)");
  const observer = new IntersectionObserver((entries) => {
    for (const { target, isIntersecting } of entries) {
      if (!isIntersecting) continue;
      target.classList.add("section-visible");
      observer.unobserve(target);
    }
  }, { threshold: 0 });
  sections.forEach((section) => observer.observe(section));
}

function patchCounter(currentNode, nextNode) {
  for (const attr of ["data-number", "data-value", "data-decimals", "data-min-digits", "data-decimal", "data-grouping"]) {
    if (nextNode.hasAttribute(attr)) currentNode.setAttribute(attr, nextNode.getAttribute(attr));
    else currentNode.removeAttribute(attr);
  }
  const currentHidden = currentNode.querySelector(".ak-visually-hidden");
  const nextHidden = nextNode.querySelector(".ak-visually-hidden");
  if (currentHidden && nextHidden) currentHidden.textContent = nextHidden.textContent;
  const currentStatic = currentNode.querySelector("[data-ak-counter-static]");
  const nextStatic = nextNode.querySelector("[data-ak-counter-static]");
  if (currentStatic && nextStatic) currentStatic.textContent = nextStatic.textContent;
}

function patchReplacement(target, replacement) {
  const currentChart = target.matches?.("figure[data-ak-chart]")
    ? target
    : target.querySelector?.("figure[data-ak-chart]");
  const nextChart = replacement.matches?.("figure[data-ak-chart]")
    ? replacement
    : replacement.querySelector?.("figure[data-ak-chart]");
  if (currentChart && nextChart && updateChart(currentChart, nextChart)) {
    const oldCheckpoint = target.querySelector(".history-checkpoint-label");
    const newCheckpoint = replacement.querySelector(".history-checkpoint-label");
    if (oldCheckpoint && newCheckpoint) oldCheckpoint.replaceWith(newCheckpoint);
    else if (newCheckpoint) target.append(newCheckpoint);
    else if (oldCheckpoint) oldCheckpoint.remove();
    return;
  }
  target.replaceWith(replacement);
}

function startDashboardPolling() {
  const stats = document.getElementById("dashboard-stats");
  if (!stats) return;
  let timer;
  let request;
  async function update() {
    if (request) return;
    const abort = new AbortController();
    request = abort;
    const search = location.search;
    const metric = document.querySelector('#content select[name="metric"]');
    const selected = metric?.value;
    const url = new URL(location.href);
    url.searchParams.set("live", "true");
    if (selected) url.searchParams.set("metric", selected);
    try {
      const response = await fetch(url, { signal: abort.signal });
      if (!response.ok || response.redirected) return;
      const next = new DOMParser().parseFromString(await response.text(), "text/html");
      if (abort.signal.aborted || document.hidden || activeFilter ||
          search !== location.search || selected !== metric?.value) return;
      const incomingStats = next.getElementById("dashboard-stats");
      if (!incomingStats) return;
      const slots = Array.from(stats.querySelectorAll("[data-counter-key]"));
      const updatedSlots = Array.from(incomingStats.querySelectorAll("[data-counter-key]"));
      if (slots.length === updatedSlots.length && slots.every((slot, i) => slot.dataset.counterKey === updatedSlots[i].dataset.counterKey)) {
        slots.forEach((slot, i) => {
          const currentCounter = slot.querySelector("[data-ak-counter]");
          const nextCounter = updatedSlots[i].querySelector("[data-ak-counter]");
          if (currentCounter && nextCounter) {
            patchCounter(currentCounter, nextCounter);
          } else if (slot.innerHTML !== updatedSlots[i].innerHTML) {
            slot.replaceChildren(...updatedSlots[i].children);
          }
        });
      } else {
        stats.replaceChildren(...incomingStats.children);
      }
      for (const id of ["dashboard-progress", "dashboard-recent"]) {
        const current = document.getElementById(id);
        const incoming = next.getElementById(id);
        if (current && incoming && current.innerHTML !== incoming.innerHTML && !current.contains(document.activeElement)) {
          current.replaceChildren(...incoming.children);
        }
      }
      const plot = document.querySelector("#daily-activity figure[data-ak-chart]");
      const nextPlot = next.querySelector("#daily-activity figure[data-ak-chart]");
      if (plot && nextPlot) updateChart(plot, nextPlot);
    } catch {
      // A transient connection failure leaves the current data visible.
    } finally {
      request = undefined;
    }
  }
  function visibility() {
    clearInterval(timer);
    if (document.hidden) {
      request?.abort();
    } else {
      timer = setInterval(update, 2000);
    }
  }
  document.addEventListener("visibilitychange", visibility);
  window.addEventListener("pagehide", () => {
    clearInterval(timer);
    request?.abort();
  });
  window.addEventListener("pageshow", (event) => { if (event.persisted) visibility(); });
  visibility();
}

function revealDeletes(container = document) {
  container.querySelectorAll(deleteSelector).forEach((button) => { button.hidden = false; });
}

function init() {
  setupSidebar();
  revealDeletes();
  revealSections();
  startDashboardPolling();
}

if (document.readyState === "loading") {
  document.addEventListener("DOMContentLoaded", init);
} else {
  init();
}

document.addEventListener("change", (event) => {
  const control = event.target;
  const form = control.form;
  if (!form?.hasAttribute("data-auto-submit") || control.matches("[data-live-search]")) return;
  if (control.name === "chart_metric") {
    form.querySelector('[name="target"]')?.remove();
    const syncId = form.dataset.syncForm;
    if (syncId) document.getElementById(syncId)?.querySelector('[name="target"]')?.remove();
  }
  form.requestSubmit();
});

document.addEventListener("input", (event) => {
  const control = event.target;
  if (!control.matches("[data-live-search]")) return;
  window.clearTimeout(searchTimer);
  if (!event.isComposing) searchTimer = window.setTimeout(() => control.form.requestSubmit(), 300);
});

document.addEventListener("compositionend", (event) => {
  const control = event.target;
  if (!control.matches("[data-live-search]")) return;
  window.clearTimeout(searchTimer);
  searchTimer = window.setTimeout(() => control.form.requestSubmit(), 300);
});

document.addEventListener("submit", async (event) => {
  const form = event.target;
  if (event.defaultPrevented || !form.matches("form[data-live-filter]")) return;
  event.preventDefault();
  window.clearTimeout(searchTimer);

  const url = new URL(form.action);
  const params = new URLSearchParams(new FormData(form));
  const syncId = form.dataset.syncForm;
  if (syncId) {
    const syncForm = document.getElementById(syncId);
    if (syncForm) {
      for (const [k, v] of new FormData(syncForm).entries()) {
        if (!params.has(k)) params.append(k, v);
      }
    }
  }
  url.search = params.toString();
  if (activeFilter?.url === url.href) return;
  activeFilter?.abort.abort();
  activeFilter?.targets.forEach((target) => target?.removeAttribute("aria-busy"));
  const abort = new AbortController();
  const status = document.getElementById("filter-status");
  const ids = form.dataset.liveFilter.split(" ");
  const targets = ids.map((id) => document.getElementById(id));
  const request = { url: url.href, abort, targets };
  activeFilter = request;
  targets.forEach((target) => target?.setAttribute("aria-busy", "true"));
  delete status.dataset.idle;
  status.textContent = "Updating results…";
  try {
    const response = await fetch(url, { signal: abort.signal });
    if (abort.signal.aborted) return;
    if (response.redirected) {
      location.assign(response.url);
      return;
    }
    if (!response.ok) throw new Error(`Request failed (${response.status})`);
    const next = new DOMParser().parseFromString(await response.text(), "text/html");
    if (abort.signal.aborted) return;

    const replacements = ids.map((id) => next.getElementById(id));
    if (replacements.some((item) => !item) || targets.some((item) => !item)) {
      location.assign(url);
      return;
    }
    resetDelete();
    for (const [index, target] of targets.entries()) {
      const replacement = replacements[index];
      revealDeletes(replacement);
      patchReplacement(target, replacement);
    }
    if (url.search !== location.search) {
      const method = form.querySelector("[data-live-search]") &&
        history.state?.shinchokuFilter === form.dataset.liveFilter ? "replaceState" : "pushState";
      history[method]({ shinchokuFilter: form.dataset.liveFilter }, "", url);
    }
    renderedSearch = location.search;
    delete form.dataset.filterError;
    status.dataset.idle = "";
    status.textContent = "Results updated.";
  } catch (error) {
    if (abort.signal.aborted) return;
    form.dataset.filterError = "";
    status.textContent = "Could not update results. Check your filters and try again.";
    console.error(error);
  } finally {
    if (activeFilter === request) {
      targets.forEach((target) => target?.removeAttribute("aria-busy"));
      activeFilter = undefined;
    }
  }
});

window.addEventListener("popstate", () => {
  if (location.search !== renderedSearch) location.reload();
});
