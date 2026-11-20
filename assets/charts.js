import "/assets/vendor/chart.umd.min.js";

const instances = new Map();
const reducedMotion = matchMedia("(prefers-reduced-motion: reduce)");
const systemTheme = matchMedia("(prefers-color-scheme: dark)");
const number = new Intl.NumberFormat(undefined, { maximumFractionDigits: 6 });
const compact = new Intl.NumberFormat(undefined, { notation: "compact", maximumFractionDigits: 1 });

function mount(plot) {
  let data = JSON.parse(plot.dataset.plot);
  if (!data.labels.length) return;
  const isActivity = data.kind === "activity";
  const format = (value, formatter = number) => {
    const suffix = { hours: " h", percentage: "%", "percentage points": " pp" }[data.unit] ?? "";
    return formatter.format(value) + suffix;
  };
  const css = getComputedStyle(plot);
  const token = (name) => css.getPropertyValue(name).trim();
  const color = token(data.color === "yellow" ? "--chart-yellow" : "--accent");
  const muted = token("--muted");
  const grid = token("--border");
  const surface = token("--surface");
  const text = token("--text");

  const gradient = (context) => {
    const { chart } = context;
    if (!chart.chartArea) return "transparent";
    const { top, bottom } = chart.chartArea;
    const fill = chart.ctx.createLinearGradient(0, top, 0, bottom);
    fill.addColorStop(0, color + "33");
    fill.addColorStop(1, color + "02");
    return fill;
  };
  const datasets = [{
    label: data.label,
    data: data.values,
    borderColor: color,
    backgroundColor: gradient,
    borderWidth: 2,
    fill: isActivity ? "origin" : "start",
    cubicInterpolationMode: "monotone",
    pointRadius: data.values.filter((value) => value !== null).length === 1 ? 3 : 0,
    pointHoverRadius: 5,
    pointBackgroundColor: color,
    pointBorderColor: surface,
  }];
  if (data.checkpoints.length) {
    datasets.push({
      label: "Checkpoint",
      data: data.checkpoints.map(([index, y]) => ({ x: data.labels[index], y })),
      order: -1,
      showLine: false,
      pointRadius: 4,
      pointStyle: "rectRot",
      pointHoverRadius: 6,
      pointBackgroundColor: surface,
      pointBorderColor: token("--chart-yellow"),
      pointBorderWidth: 2,
    });
  }

  const layer = document.createElement("div");
  layer.className = "plot-canvas";
  const canvas = document.createElement("canvas");
  canvas.setAttribute("aria-hidden", "true");
  const summary = document.createElement("span");
  summary.className = "visually-hidden";
  summary.setAttribute("role", "status");
  layer.append(canvas, summary);
  plot.prepend(layer);

  try {
    const cursor = {
      id: "point-guide",
      beforeDatasetsDraw(chart) {
        const active = chart.getActiveElements()[0];
        if (!active) return;
        const { ctx, chartArea: { top, bottom } } = chart;
        const x = active.element.x;
        ctx.save();
        ctx.strokeStyle = muted + "85";
        ctx.setLineDash([3, 4]);
        ctx.beginPath();
        ctx.moveTo(x, top);
        ctx.lineTo(x, bottom);
        ctx.stroke();
        ctx.restore();
      },
    };
    const chart = new window.Chart(canvas, {
      type: "line",
      plugins: [cursor],
      data: { labels: data.labels, datasets },
      options: {
        maintainAspectRatio: false,
        animation: reducedMotion.matches ? false : { duration: 470, easing: "easeOutQuart" },
        color: muted,
        font: { family: css.fontFamily, size: 11 },
        interaction: { mode: "nearest", axis: "x", intersect: false },
        layout: { padding: { top: 10, right: 12 } },
        scales: {
          x: {
            grid: { display: false },
            border: { color: grid },
            ticks: {
              color: muted,
              maxRotation: 0,
              maxTicksLimit: 7,
              padding: 8,
              callback(index) {
                return this.getLabelForValue(index).replace(/^(\d{2} [A-Z][a-z]{2}) \d{4}$/, "$1");
              },
            },
          },
          y: {
            beginAtZero: isActivity || data.ceiling !== null,
            suggestedMax: data.ceiling ?? (isActivity && data.values.every((value) => !value) ? 1 : undefined),
            border: { display: false },
            grid: { color: grid, drawTicks: false },
            ticks: { color: muted, maxTicksLimit: 5, padding: 9, callback: (value) => format(value, compact) },
          },
        },
        plugins: {
          legend: { display: false },
          tooltip: {
            backgroundColor: surface,
            borderColor: grid,
            borderWidth: 1,
            titleColor: text,
            bodyColor: text,
            padding: 11,
            displayColors: false,
            callbacks: {
              label: (item) => `${item.dataset.label}: ${format(item.parsed.y)}`,
              afterLabel: (item) => data.details[item.dataIndex],
            },
          },
        },
      },
    });
    layer.tabIndex = 0;
    layer.setAttribute("role", "group");
    layer.setAttribute("aria-label", `${data.label} chart. Use arrow keys to read each point.`);
    let selected = -1;
    function showPoint(index) {
      selected = index;
      const value = data.values[index];
      const checkpointIndex = data.checkpoints.findIndex(([day]) => day === index);
      const checkpoint = data.checkpoints[checkpointIndex];
      const details = data.details[index] ? `. ${data.details[index]}` : "";
      const checkpointLabel = checkpoint ? `. Checkpoint: ${format(checkpoint[1])}` : "";
      summary.textContent = `${data.labels[index]}: ${value === null ? "No data" : format(value)}${details}${checkpointLabel}`;
      const items = [];
      if (value !== null) items.push({ datasetIndex: 0, index });
      if (checkpoint) items.push({ datasetIndex: 1, index: checkpointIndex });
      chart.setActiveElements(items);
      chart.tooltip.setActiveElements(items, { x: chart.scales.x.getPixelForValue(index), y: chart.chartArea.top });
      chart.update("none");
    }
    layer.addEventListener("focus", () => showPoint(selected < 0 ? data.labels.length - 1 : selected));
    layer.addEventListener("keydown", (event) => {
      const index = {
        ArrowLeft: selected - 1, ArrowRight: selected + 1, Home: 0, End: data.labels.length - 1,
      }[event.key];
      if (!Number.isInteger(index)) return;
      event.preventDefault();
      showPoint(Math.max(0, Math.min(data.labels.length - 1, index)));
    });
    layer.addEventListener("blur", () => {
      chart.setActiveElements([]);
      chart.tooltip.setActiveElements([], { x: 0, y: 0 });
      chart.update("none");
    });

    const update = () => {
      data = JSON.parse(plot.dataset.plot);
      chart.data.labels = data.labels;
      chart.data.datasets[0].data = data.values;
      chart.update();
    };
    instances.set(plot, { chart, layer, update });
    plot.classList.add("plot-enhanced");
  } catch (error) {
    layer.remove();
    plot.classList.add("plot-unavailable");
    console.error("Could not display chart", error);
  }
}

export function refreshCharts(restyle = false) {
  for (const [plot, { chart, layer }] of instances) {
    if (!restyle && plot.isConnected) continue;
    chart.destroy();
    layer.remove();
    plot.classList.remove("plot-enhanced");
    instances.delete(plot);
  }
  document.querySelectorAll("[data-plot]:not(.plot-enhanced, .plot-unavailable)").forEach(mount);
}

export function updateChart(plot, next) {
  if (plot.dataset.plot === next.dataset.plot) return;
  plot.dataset.plot = next.dataset.plot;
  plot.querySelector(".plot-fallback")?.replaceWith(next.querySelector(".plot-fallback"));
  instances.get(plot)?.update();
}

systemTheme.addEventListener("change", () => refreshCharts(true));
reducedMotion.addEventListener("change", () => refreshCharts(true));
