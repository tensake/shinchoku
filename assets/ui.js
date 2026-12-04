(() => {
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

  document.addEventListener("click", (event) => {
    if (event.defaultPrevented || event.button !== 0 || event.ctrlKey || event.altKey ||
        event.metaKey || event.shiftKey || !event.detail) return;
    const link = event.target.closest(".sidebar a");
    if (!link || link.origin !== location.origin || link.href === location.href ||
        link.target || link.hasAttribute("download") || !root.hasAttribute("data-sidebar-collapsed")) return;

    try {
      sessionStorage.setItem("shinchoku-sidebar-handoff", JSON.stringify({
        route: link.pathname + link.search, time: Date.now(), x: event.clientX, y: event.clientY,
        expand: link.closest(".sidebar").matches(":hover"),
      }));
    } catch {
      // Navigation works without a handoff.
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
    const participation = event.target.closest(".leaderboard-participation form");
    const filters = document.querySelector(".leaderboard-controls [data-live-filter]");
    if (participation && filters) {
      for (const field of ["period", "metric"]) {
        participation.elements[field].value = filters.elements[field].value;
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
  let library;
  import("/assets/aikyatchi.js").then((module) => { library = module; }).catch((error) => {
    console.error("Could not load Aikyatchi enhancements", error);
  });
  let renderedSearch = location.search;

  // Fetched fragments carry layout declarations as data. Apply them through CSSOM
  // so a new chart frame does not depend on the initial page's inline style hashes.
  function applyComponentStyle(element, declarations) {
    for (const declaration of declarations.split(";")) {
      const colon = declaration.indexOf(":");
      if (colon < 0) continue;
      element.style.setProperty(declaration.slice(0, colon), declaration.slice(colon + 1));
    }
  }

  function restoreComponentStyles(container) {
    if (container.hasAttribute("data-component-style")) {
      applyComponentStyle(container, container.dataset.componentStyle);
      delete container.dataset.componentStyle;
    }
    container.querySelectorAll("[data-component-style]").forEach((element) => {
      applyComponentStyle(element, element.dataset.componentStyle);
      delete element.dataset.componentStyle;
    });
  }

  function patchChart(current, next) {
    const plot = current?.querySelector(":scope > figure[data-ak-chart]");
    const incoming = next?.querySelector(":scope > figure[data-ak-chart]");
    if (!plot || !incoming || plot.dataset.akChart !== incoming.dataset.akChart) return false;
    if (plot.dataset.akFrame === incoming.dataset.akFrame &&
        plot.getAttribute("aria-label") === incoming.getAttribute("aria-label") &&
        plot.querySelector("figcaption")?.textContent === incoming.querySelector("figcaption")?.textContent) return true;
    if (!library?.updateChart(plot, incoming)) return false;
    applyComponentStyle(plot, incoming.dataset.componentStyle ?? "");
    restoreComponentStyles(plot);
    return true;
  }

  function patchAnimatedResults(current, next) {
    if (!current.hasAttribute("data-ak-log") || !next.hasAttribute("data-ak-log")) return false;
    const content = current.querySelector("[data-ak-log-content]");
    const incoming = next.querySelector("[data-ak-log-content]");
    if (!content || !incoming) return false;
    if (!content.isEqualNode(incoming)) {
      restoreComponentStyles(incoming);
      content.replaceChildren(...incoming.childNodes);
    }
    return true;
  }

  function patchCounter(current, next) {
    if (current.dataset.value === next.dataset.value &&
        current.dataset.number === next.dataset.number) return;
    current.dataset.value = next.dataset.value;
    current.dataset.number = next.dataset.number;
    current.querySelector(".ak-visually-hidden").textContent =
      next.querySelector(".ak-visually-hidden").textContent;
    current.querySelector("[data-ak-counter-static]").textContent = next.dataset.number;
  }

  function patchContents(current, next) {
    if (current && next && !current.isEqualNode(next) && !current.contains(document.activeElement)) {
      restoreComponentStyles(next);
      current.replaceChildren(...next.childNodes);
    }
  }

  function startDashboardPolling() {
    const stats = document.querySelector("#dashboard-stats [data-ak-carousel-track]");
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
        const response = await fetch(url, { signal: abort.signal, headers: { "X-Shinchoku-Fragment": "1" } });
        if (!response.ok || response.redirected) return;
        const next = new DOMParser().parseFromString(await response.text(), "text/html");
        if (abort.signal.aborted || document.hidden || activeFilter ||
            search !== location.search || selected !== metric?.value) return;
        const incomingStats = next.querySelector("#dashboard-stats [data-ak-carousel-track]");
        if (!incomingStats) return;
        const cards = new Map(Array.from(stats.children, (item) => [item.firstElementChild.dataset.stat, item]));
        const updated = Array.from(incomingStats.children, (item) => {
          const existing = cards.get(item.firstElementChild.dataset.stat);
          if (!existing) {
            restoreComponentStyles(item);
            return item;
          }
          patchCounter(existing.querySelector("[data-ak-counter]"), item.querySelector("[data-ak-counter]"));
          return existing;
        });
        if (updated.length !== stats.children.length || updated.some((card, index) => card !== stats.children[index])) {
          stats.replaceChildren(...updated);
        }

        const progress = document.getElementById("dashboard-progress");
        const incomingProgress = next.getElementById("dashboard-progress");
        if (progress && incomingProgress) {
          patchCounter(progress.querySelector("[data-ak-counter]"), incomingProgress.querySelector("[data-ak-counter]"));
          const bar = progress.querySelector("progress");
          const newValue = incomingProgress.querySelector("progress").getAttribute("value");
          if (bar.getAttribute("value") !== newValue) {
            bar.setAttribute("value", newValue);
            progress.querySelector(".ak-progress-fill").style.setProperty("--ak-progress-value", newValue + "%");
          }
          for (const id of ["dashboard-stage", "dashboard-preset"]) {
            patchContents(document.getElementById(id), next.getElementById(id));
          }
        } else if (incomingProgress) {
          restoreComponentStyles(incomingProgress);
          document.getElementById("dashboard-insights").append(incomingProgress);
        } else if (!progress?.contains(document.activeElement)) {
          progress?.remove();
        }

        patchContents(document.querySelector("#dashboard-recent [data-ak-log-content]"),
          next.querySelector("#dashboard-recent [data-ak-log-content]"));
        patchContents(document.getElementById("dashboard-connect"), next.getElementById("dashboard-connect"));
        const chart = document.getElementById("daily-activity");
        const incomingChart = next.getElementById("daily-activity");
        if (incomingChart && !patchChart(chart, incomingChart)) patchContents(chart, incomingChart);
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
        timer = setInterval(update, 3000);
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

  document.addEventListener("DOMContentLoaded", () => {
    setupSidebar();
    revealDeletes();
    startDashboardPolling();
    document.querySelectorAll("form[data-live-filter] [data-ak-search-query]").forEach((input) => {
      input.required = false;
    });
  });

  document.addEventListener("change", (event) => {
    const control = event.target;
    const form = control.form;
    if (!form?.hasAttribute("data-auto-submit") || control.matches("[data-ak-search-query]")) return;
    if (control.name === "chart_metric") form.querySelector('[name="target"]')?.remove();
    form.requestSubmit();
  });

  document.addEventListener("input", (event) => {
    const control = event.target;
    if (!control.matches("[data-ak-search-query]")) return;
    window.clearTimeout(searchTimer);
    if (!event.isComposing) searchTimer = window.setTimeout(() => control.form.requestSubmit(), 300);
  });

  document.addEventListener("compositionend", (event) => {
    const control = event.target;
    if (!control.matches("[data-ak-search-query]")) return;
    window.clearTimeout(searchTimer);
    searchTimer = window.setTimeout(() => control.form.requestSubmit(), 300);
  });

  // Aikyatchi expects a query when submitting a search. Here an empty query clears it.
  document.addEventListener("submit", (event) => {
    const form = event.target;
    if (event.defaultPrevented || !form.matches("form[data-live-filter][data-ak-search]")) return;
    if (form.querySelector("[data-ak-search-query]").value.trim()) return;
    event.stopPropagation();
    updateFilter(event);
  }, true);

  document.addEventListener("submit", updateFilter);

  async function updateFilter(event) {
    const form = event.target;
    if (event.defaultPrevented || !form.matches("form[data-live-filter]")) return;
    event.preventDefault();
    window.clearTimeout(searchTimer);

    const url = new URL(form.action);
    url.search = new URLSearchParams(new FormData(form)).toString();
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
      const response = await fetch(url, { signal: abort.signal, headers: { "X-Shinchoku-Fragment": "1" } });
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
        if (!patchChart(target, replacement) && !patchAnimatedResults(target, replacement)) {
          restoreComponentStyles(replacement);
          target.replaceWith(replacement);
        }
      }
      if (url.search !== location.search) {
        const method = form.querySelector("[data-ak-search-query]") &&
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
  }

  window.addEventListener("popstate", () => {
    if (location.search !== renderedSearch) location.reload();
  });
})();
