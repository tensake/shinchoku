(() => {
    const field = (id) => document.getElementById(id);
    const status = field("private-status");
    if (!status) return;
    const keyInput = field("private-key");
    const output = field("private-generated");
    const records = field("private-records");
    const save = field("private-save");
    const previous = field("private-prev");
    const next = field("private-next");
    const encoder = new TextEncoder();
    const decoder = new TextDecoder();
    const endpoint = "/private-logs/data";
    const pageSize = 20;
    let key;
    let offset = 0;

    const encode64 = (bytes) => {
        let binary = "";
        for (const byte of new Uint8Array(bytes)) binary += String.fromCharCode(byte);
        return btoa(binary);
    };
    const decode64 = (text) => Uint8Array.from(atob(text), (ch) => ch.charCodeAt(0));
    const aad = (id) => encoder.encode("shinchoku-private-v1:" + id);

    async function request(url, options) {
        const response = await fetch(url, options);
        if (!response.ok) {
            const detail = await response.json().catch(() => ({}));
            throw new Error(detail.error || "The request failed. Check your session and privacy mode.");
        }
        return response;
    }

    async function showPage(start) {
        const selectedKey = key;
        const page = await (await request(endpoint + "?max=" + (pageSize + 1) + "&offset=" + start)).json();
        const fragment = document.createDocumentFragment();
        for (const record of page.slice(0, pageSize)) {
            const item = document.createElement("details");
            const label = document.createElement("summary");
            const data = document.createElement("pre");
            try {
                const clear = await crypto.subtle.decrypt({
                    name: "AES-GCM", iv: decode64(record.nonce), additionalData: aad(record.external_id),
                }, selectedKey, decode64(record.ciphertext));
                const value = JSON.parse(decoder.decode(clear));
                const entry = value.entry ?? value;
                label.textContent = [entry.occurred_at, entry.metric ?? entry.kind, entry.amount ?? entry.term]
                    .filter((part) => part !== undefined && part !== null).join(" · ") || record.created_at;
                data.textContent = JSON.stringify(value, null, 2);
            } catch {
                label.textContent = "Could not decrypt this record · " + record.created_at;
                data.textContent = "Use the key that was active when this record was saved.";
            }
            const remove = document.createElement("button");
            remove.type = "button";
            remove.className = "button";
            remove.textContent = "Delete encrypted record";
            remove.onclick = safe(async () => {
                if (!window.confirm("Delete this encrypted record?")) return;
                await request(endpoint + "/" + encodeURIComponent(record.id), { method: "DELETE" });
                await showPage(offset);
            });
            item.append(label, data, remove);
            fragment.append(item);
        }
        if (key !== selectedKey) return;
        records.replaceChildren(fragment);
        if (!page.length) records.textContent = "No encrypted records on this page.";
        offset = start;
        previous.disabled = offset === 0;
        next.disabled = page.length <= pageSize;
    }

    function safe(fn) {
        return async (event) => {
            event?.preventDefault();
            try {
                status.textContent = "";
                if (!window.crypto?.subtle) throw new Error("Private logs require HTTPS or localhost.");
                await fn();
            } catch (error) {
                status.textContent = error.message;
            }
        };
    }

    field("private-generate").onclick = safe(() => {
        const hex = Array.from(crypto.getRandomValues(new Uint8Array(32)),
            (byte) => byte.toString(16).padStart(2, "0")).join("");
        keyInput.value = hex;
        output.textContent = hex;
        output.hidden = false;
    });

    field("private-unlock").onclick = safe(async () => {
        const hex = keyInput.value.trim();
        if (!/^[0-9a-fA-F]{64}$/.test(hex)) throw new Error("Enter the 64-character encryption key.");
        const bytes = Uint8Array.from(hex.match(/.{2}/g), (pair) => Number.parseInt(pair, 16));
        key = await crypto.subtle.importKey("raw", bytes, "AES-GCM", false, ["encrypt", "decrypt"]);
        keyInput.value = "";
        output.hidden = true;
        output.textContent = "";
        if (save) save.disabled = false;
        await showPage(0);
    });

    previous.onclick = safe(() => showPage(Math.max(0, offset - pageSize)));
    next.onclick = safe(() => showPage(offset + pageSize));

    if (save) field("private-add").onsubmit = safe(async () => {
        if (!key) throw new Error("Unlock with your encryption key first.");
        const amount = field("private-amount").valueAsNumber;
        if (!Number.isFinite(amount) || amount < 0) throw new Error("Enter a valid amount.");
        const external_id = crypto.randomUUID();
        const nonce = crypto.getRandomValues(new Uint8Array(12));
        const record = {
            kind: "metric",
            entry: { metric: field("private-metric").value, amount, source: "manual",
                note: field("private-note").value, occurred_at: new Date().toISOString() },
        };
        const ciphertext = await crypto.subtle.encrypt({
            name: "AES-GCM", iv: nonce, additionalData: aad(external_id),
        }, key, encoder.encode(JSON.stringify(record)));
        await request(endpoint, { method: "POST", headers: { "Content-Type": "application/json" },
            body: JSON.stringify({ version: 1, external_id, nonce: encode64(nonce), ciphertext: encode64(ciphertext) }) });
        field("private-add").reset();
        await showPage(0);
        status.textContent = "Encrypted record saved.";
    });
})();
