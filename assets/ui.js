(() => {
  const root = document.documentElement;
  root.dataset.enhanced = "";
  const desktop = matchMedia("(min-width: 761px)");
  let sidebarHandoff;
  let navHandoff;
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
      navHandoff = handoff;
      if (handoff.group) root.dataset.navEntry = handoff.group;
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

  function setupNavIndicators() {
    const motion = matchMedia("(prefers-reduced-motion: no-preference)");
    document.querySelectorAll("[data-nav-indicator]").forEach((nav) => {
      const selector = "a, button";
      const current = nav.querySelector('[aria-current="page"]');
      const resting = nav.matches(".sidebar *") ? null : current;
      let carried = current && nav.dataset.navIndicator === navHandoff?.group;
      let pointed = carried ? current : null;
      let focused;
      let committed;
      let exiting;
      const moveMarker = () => {
        const target = committed ?? pointed ?? focused ?? exiting ?? resting;
        nav.toggleAttribute("data-nav-marker", Boolean(target));
        if (!target) return;
        const item = target.getBoundingClientRect();
        const container = nav.getBoundingClientRect();
        nav.style.setProperty("--marker-x", `${item.left - container.left - nav.clientLeft}px`);
        nav.style.setProperty("--marker-y", `${item.top - container.top - nav.clientTop}px`);
        nav.style.setProperty("--marker-width", `${item.width}px`);
        nav.style.setProperty("--marker-height", `${item.height}px`);
      };
      const finishExit = () => {
        exiting = null;
        delete nav.dataset.navExiting;
        moveMarker();
      };
      function hover(event) {
        if (event.pointerType === "touch") return;
        const target = event.target.closest(selector);
        if (!target || !nav.contains(target) || target === pointed) return;
        const following = Boolean(pointed || exiting);
        if (following) delete nav.dataset.navEntering;
        else if ("navMotion" in nav.dataset) nav.dataset.navEntering = "";
        nav.toggleAttribute("data-nav-following", following);
        pointed = target;
        carried = false;
        finishExit();
      }
      const resetHover = () => {
        const wasPointed = pointed;
        pointed = null;
        carried = false;
        delete nav.dataset.navEntering;
        delete nav.dataset.navFollowing;
        delete nav.dataset.navPressed;
        if (wasPointed && wasPointed !== resting && !focused && !committed &&
            motion.matches && "navMotion" in nav.dataset) {
          exiting = wasPointed;
          nav.dataset.navExiting = "";
        }
        moveMarker();
      };
      nav.addEventListener("animationend", (event) => {
        if (event.target === nav && event.animationName === "nav-highlight-out") finishExit();
      });
      motion.addEventListener("change", () => { if (exiting) finishExit(); });
      nav.addEventListener("pointerover", hover);
      nav.addEventListener("pointerleave", resetHover);
      nav.closest(".sidebar")?.querySelector(".brand")?.addEventListener("pointerenter", resetHover);
      if (carried) {
        document.addEventListener("pointermove", (event) => {
          if (carried && !nav.contains(event.target) &&
              (event.clientX !== navHandoff.x || event.clientY !== navHandoff.y)) resetHover();
        });
      }
      nav.addEventListener("pointerdown", (event) => {
        if (event.button === 0 && event.target.closest(selector)) nav.dataset.navPressed = "";
      });
      const release = () => delete nav.dataset.navPressed;
      window.addEventListener("pointerup", release);
      window.addEventListener("pointercancel", release);
      window.addEventListener("blur", release);
      nav.addEventListener("focusin", (event) => {
        focused = event.target.matches(":focus-visible") ? event.target.closest(selector) : null;
        moveMarker();
      });
      nav.addEventListener("focusout", () => {
        focused = null;
        moveMarker();
      });
      nav.addEventListener("shinchoku:navigate", (event) => {
        committed = event.detail;
        delete nav.dataset.navEntering;
        release();
        finishExit();
      });
      window.addEventListener("pageshow", ({ persisted }) => {
        if (!persisted) return;
        committed = null;
        finishExit();
        resetHover();
      });
      const resize = new ResizeObserver(moveMarker);
      resize.observe(nav);
      nav.querySelectorAll(selector).forEach((target) => resize.observe(target));
      moveMarker();
      nav.dataset.navReady = "";
      requestAnimationFrame(() => requestAnimationFrame(() => { nav.dataset.navMotion = ""; }));
    });
  }

  let navigationTimer;
  document.addEventListener("click", (event) => {
    if (event.defaultPrevented || event.button !== 0 || event.ctrlKey || event.altKey ||
        event.metaKey || event.shiftKey) return;
    const link = event.target.closest(".sidebar a, [data-nav-indicator] a");
    if (!link || link.origin !== location.origin || link.href === location.href ||
        link.target || link.hasAttribute("download")) return;

    const nav = link.closest("[data-nav-indicator]");
    nav?.dispatchEvent(new CustomEvent("shinchoku:navigate", { detail: link }));
    try {
      sessionStorage.setItem("shinchoku-sidebar-handoff", JSON.stringify({
        route: link.pathname + link.search, time: Date.now(), x: event.clientX, y: event.clientY,
        group: nav?.dataset.navIndicator,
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
  let charts;
  let renderedSearch = location.search;

  function refreshCharts() {
    if (!charts && !document.querySelector("[data-plot]")) return;
    charts ??= import("/assets/charts.js");
    charts.then(({ refreshCharts }) => refreshCharts())
      .catch((error) => {
        document.querySelectorAll("[data-plot]").forEach((plot) => plot.classList.add("plot-unavailable"));
        console.error("Could not load charts", error);
      });
  }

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

  function rollCounter(counter, next) {
    const current = counter.querySelector(".counter-current");
    const label = next.querySelector(".counter-current").textContent;
    const oldValue = counter.dataset.value;
    counter.dataset.value = next.dataset.value;
    if (current.textContent === label) return;
    counter.querySelector(".counter-outgoing")?.remove();
    const decrease = oldValue !== "" && Number(next.dataset.value) < Number(oldValue);
    if (matchMedia("(prefers-reduced-motion: reduce)").matches || !current.animate) {
      current.textContent = label;
      return;
    }
    const outgoing = current.cloneNode(true);
    outgoing.className = "counter-outgoing";
    outgoing.setAttribute("aria-hidden", "true");
    counter.append(outgoing);
    current.getAnimations().forEach((animation) => animation.cancel());
    current.textContent = label;
    const timing = { duration: 280, easing: "cubic-bezier(.2,.7,.2,1)" };
    current.animate([{ transform: `translateY(${decrease ? "100%" : "-100%"})` }, { transform: "none" }], timing);
    outgoing.animate([{ transform: "none" }, { transform: `translateY(${decrease ? "-100%" : "100%"})` }], timing)
      .finished.then(() => outgoing.remove(), () => outgoing.remove());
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
        const module = await charts?.catch(() => null);
        if (abort.signal.aborted || document.hidden || activeFilter ||
            search !== location.search || selected !== metric?.value) return;
        const incomingStats = next.getElementById("dashboard-stats");
        if (!incomingStats) return;
        const counters = Array.from(stats.querySelectorAll("[data-counter]"));
        const updated = Array.from(incomingStats.querySelectorAll("[data-counter]"));
        if (counters.length === updated.length && counters.every((counter, i) => counter.dataset.counter === updated[i].dataset.counter)) {
          counters.forEach((counter, i) => rollCounter(counter, updated[i]));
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
        const plot = document.querySelector("#daily-activity [data-plot]");
        const nextPlot = next.querySelector("#daily-activity [data-plot]");
        if (plot && nextPlot) module?.updateChart(plot, nextPlot);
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

  document.addEventListener("DOMContentLoaded", () => {
    setupSidebar();
    setupNavIndicators();
    revealDeletes();
    refreshCharts();
    revealSections();
    startDashboardPolling();
  });

  document.addEventListener("change", (event) => {
    const control = event.target;
    const form = control.form;
    if (!form?.hasAttribute("data-auto-submit") || control.matches("[data-live-search]")) return;
    if (control.name === "chart_metric") form.querySelector('[name="target"]')?.remove();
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
        target.replaceWith(replacement);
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
      refreshCharts();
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
})();
