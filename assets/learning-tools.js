const panel = document.querySelector(".kanji-panel");
if (panel) {
    const controls = panel.querySelector(".kanji-controls");
    const grid = panel.querySelector(".kanji-tiles");
    const tiles = Array.from(grid.children);
    const extras = controls.querySelector("[data-kanji-extras]");
    const exportButton = panel.querySelector("[data-kanji-export]");
    const status = panel.querySelector("[data-kanji-status]");

    controls.hidden = false;
    exportButton.hidden = false;
    controls.addEventListener("change", () => {
        const byMaturity = controls.querySelector('input[name="kanji_sort"]:checked').value === "maturity";
        const sorted = byMaturity
            ? tiles.slice().sort((a, b) => Number(b.dataset.days) - Number(a.dataset.days))
            : tiles;
        const fragment = document.createDocumentFragment();
        for (const tile of sorted) {
            tile.hidden = tile.hasAttribute("data-extra") && !extras?.checked;
            fragment.append(tile);
        }
        grid.replaceChildren(fragment);
        grid.parentElement.scrollTop = 0;
    });

    exportButton.addEventListener("click", async () => {
        exportButton.disabled = true;
        status.hidden = true;
        try {
            const blob = await kanjiImage(panel, grid);
            const link = document.createElement("a");
            const url = URL.createObjectURL(blob);
            link.href = url;
            link.download = "shinchoku-kanji-grid.png";
            document.body.append(link);
            link.click();
            link.remove();
            setTimeout(() => URL.revokeObjectURL(url), 1000);
        } catch (error) {
            status.textContent = "Could not save the kanji grid. Try again.";
            status.hidden = false;
        } finally {
            exportButton.disabled = false;
        }
    });
}

async function kanjiImage(panel, grid) {
    await document.fonts.ready;
    const tiles = Array.from(grid.children).filter((tile) => !tile.hidden);
    const legend = Array.from(panel.querySelectorAll(".kanji-legend li"));
    const columns = Math.max(46, Math.ceil(Math.sqrt(tiles.length)));
    const gap = 3;
    const padding = 30;
    const header = 154;
    const tileSize = Math.min(42, Math.floor(3900 / columns) - gap);
    const step = tileSize + gap;
    const canvas = document.createElement("canvas");
    canvas.width = padding * 2 + columns * step - gap;
    canvas.height = header + Math.ceil(tiles.length / columns) * step - gap + padding;
    const ctx = canvas.getContext("2d");
    if (!ctx) throw new Error("Canvas is unavailable");

    const style = getComputedStyle(panel);
    const ink = getComputedStyle(panel.querySelector("h2")).color;
    const surface = style.getPropertyValue("--kanji-export-surface").trim();
    ctx.fillStyle = surface;
    ctx.fillRect(0, 0, canvas.width, canvas.height);
    ctx.fillStyle = ink;
    ctx.font = "bold 39px system-ui";
    ctx.fillText("Shinchoku · Kanji grid", padding, 55);
    ctx.font = "22px system-ui";
    const stats = Array.from(panel.querySelectorAll(".kanji-stats div"), (stat) =>
        `${stat.querySelector("dt").textContent} ${stat.querySelector("dd").textContent}`);
    ctx.fillText(stats.join("   ·   "), padding, 94);

    let legendX = padding;
    const colors = legend.map((item) => {
        const swatch = getComputedStyle(item.firstElementChild);
        const label = item.textContent;
        ctx.fillStyle = swatch.backgroundColor;
        ctx.fillRect(legendX, 111, 24, 20);
        ctx.fillStyle = ink;
        ctx.fillText(label, legendX + 34, 129);
        legendX += 62 + ctx.measureText(label).width;
        return [swatch.backgroundColor, swatch.color];
    });

    ctx.font = `${Math.floor(tileSize * 0.68)}px ${getComputedStyle(grid).fontFamily}`;
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    tiles.forEach((tile, i) => {
        const x = padding + (i % columns) * step;
        const y = header + Math.floor(i / columns) * step;
        const [background, foreground] = colors[Number(tile.dataset.level)];
        ctx.fillStyle = background;
        ctx.fillRect(x, y, tileSize, tileSize);
        ctx.fillStyle = foreground;
        ctx.fillText(tile.querySelector(".kanji-character").textContent, x + tileSize / 2, y + tileSize / 2);
    });
    return new Promise((resolve, reject) => canvas.toBlob(
        (blob) => blob ? resolve(blob) : reject(new Error("PNG encoding failed")), "image/png",
    ));
}

for (const form of document.querySelectorAll("[data-schedule-form]")) {
    const repetition = form.elements.pattern;
    const options = form.querySelectorAll("[data-schedule-option]");
    const sync = () => {
        for (const group of options) {
            group.hidden = group.dataset.scheduleOption !== repetition.value;
            group.disabled = group.hidden;
        }
        form.querySelector("[data-schedule-interval-unit]").textContent =
            repetition.value === "daily" ? "days" : repetition.value === "weekly" ? "weeks" : "months";
    };
    repetition.addEventListener("change", sync);
    sync();
    const zone = form.elements.timezone;
    if (zone.hasAttribute("data-default-timezone")) {
        zone.value = Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
        const now = new Date();
        const today = [now.getFullYear(), String(now.getMonth() + 1).padStart(2, "0"),
            String(now.getDate()).padStart(2, "0")].join("-");
        form.elements.start_date.value = today;
    }
}
