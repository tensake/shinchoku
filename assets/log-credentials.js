(() => {
    const encoder = new TextEncoder();
    const field = (id) => document.getElementById(id);
    const endpoint = "/settings/data/encryption/credentials";
    const random = (length) => crypto.getRandomValues(new Uint8Array(length));
    const from64 = (text) => Uint8Array.from(atob(text), (character) => character.charCodeAt(0));
    const to64 = (bytes) => btoa(String.fromCharCode(...new Uint8Array(bytes)));
    const toHex = (bytes) => Array.from(new Uint8Array(bytes), (byte) => byte.toString(16).padStart(2, "0")).join("");
    const aad = (salt) => encoder.encode("shinchoku-log-key-v1:" + salt);
    const importKey = (raw) => crypto.subtle.importKey("raw", raw, "AES-GCM", false, ["encrypt", "decrypt"]);

    async function request(url, options) {
        const response = await fetch(url, { redirect: "error", ...options });
        if (!response.ok) {
            const body = await response.json().catch(() => ({}));
            if (response.status === 401) throw new Error("Shinchoku rejected the username or password.");
            if (response.status === 429) throw new Error("Too many sign-in attempts. Try again later.");
            throw new Error(body.error || "Shinchoku could not complete the request.");
        }
        return response.json();
    }

    async function derive(password, salt) {
        if (!window.crypto?.subtle) throw new Error("Encrypted logs require HTTPS or localhost.");
        const bytes = from64(salt);
        if (bytes.length !== 16) throw new Error("Invalid account salt.");
        const input = await crypto.subtle.importKey("raw", encoder.encode(password), "PBKDF2", false, ["deriveKey"]);
        const root = await crypto.subtle.deriveKey({
            name: "PBKDF2", hash: "SHA-256", salt: bytes, iterations: 600000,
        }, input, { name: "HMAC", hash: "SHA-256", length: 256 }, false, ["sign"]);
        const sign = (label) => crypto.subtle.sign("HMAC", root, encoder.encode(label));
        const [auth, wrapping] = await Promise.all([
            sign("shinchoku-sign-in-v1"), sign("shinchoku-key-wrapping-v1"),
        ]);
        return { credential: "sk1." + toHex(auth), wrap: await importKey(wrapping) };
    }

    async function unwrap(wrapped, derived, expectedSalt) {
        if (wrapped.salt !== expectedSalt) throw new Error("Account credentials changed. Sign in again.");
        const nonce = from64(wrapped.nonce);
        const ciphertext = from64(wrapped.ciphertext);
        if (nonce.length !== 12 || ciphertext.length !== 48) throw new Error("Invalid encrypted log key.");
        return crypto.subtle.decrypt({
            name: "AES-GCM", iv: nonce, additionalData: aad(expectedSalt),
        }, derived.wrap, ciphertext);
    }

    function deviceKey(id, key) {
        return new Promise((resolve, reject) => {
            const open = indexedDB.open("shinchoku-log-keys", 1);
            open.onupgradeneeded = () => open.result.createObjectStore("keys");
            open.onerror = () => reject(open.error);
            open.onsuccess = () => {
                const db = open.result;
                const read = id && key === undefined;
                const transaction = db.transaction("keys", read ? "readonly" : "readwrite");
                const store = transaction.objectStore("keys");
                const operation = read ? store.get(id) : id ? store.put(key, id) : store.clear();
                transaction.oncomplete = () => { db.close(); resolve(operation.result); };
                transaction.onabort = () => { db.close(); reject(transaction.error); };
            };
        });
    }

    function handle(form, status, callback) {
        form.addEventListener("submit", async (event) => {
            event.preventDefault();
            const button = form.querySelector("button[type=submit]");
            if (button.disabled) return;
            button.disabled = true;
            status.textContent = "";
            try {
                await callback();
            } catch (error) {
                status.textContent = error.message;
            } finally {
                button.disabled = false;
            }
        });
    }

    window.shinchokuLogKey = (id) => deviceKey(id);
    const login = field("login-form");
    if (login) handle(login, field("login-status"), async () => {
        const username = login.elements.username.value;
        const password = field("login-password").value;
        const mode = await request("/api/v1/credentials?" + new URLSearchParams({ username }));
        const { salt } = mode;
        const derived = salt === null ? null : await derive(password, salt);
        const result = await request("/login", {
            method: "POST", headers: { Accept: "application/json" },
            body: new URLSearchParams({ username, password: derived?.credential ?? password }),
        });
        if (derived) {
            try {
                const raw = await unwrap(await request(endpoint), derived, salt);
                await deviceKey(result.id, await importKey(raw));
            } catch {
                // Keep sign-in available if storage is blocked or the wrapped key is damaged.
                location.assign("/settings/data#log-encryption");
                return;
            }
        }
        location.assign(result.next);
    });

    for (const logout of document.querySelectorAll('form[action="/logout"]')) {
        logout.addEventListener("submit", async (event) => {
            event.preventDefault();
            try { await deviceKey(); } finally { HTMLFormElement.prototype.submit.call(logout); }
        });
    }

    for (const launch of document.querySelectorAll("[data-open-dialog]")) {
        const dialog = field(launch.dataset.openDialog);
        if (!dialog || !dialog.showModal) continue;
        const form = dialog.querySelector("[data-password-confirmation]");
        const status = dialog.querySelector("[role=alert]");
        launch.hidden = false;
        launch.onclick = () => dialog.showModal();
        const cancel = dialog.querySelector("[data-close-dialog]");
        cancel.onclick = () => dialog.close();
        dialog.addEventListener("close", () => {
            form.reset();
            status.textContent = "";
        });
        handle(form, status, async () => {
            const password = form.elements.password.value;
            const salt = form.dataset.clientSalt;
            const credential = salt ? (await derive(password, salt)).credential : password;
            const result = await request(form.action, {
                method: "POST", headers: { Accept: "application/json" },
                body: new URLSearchParams({ password: credential }),
            });
            if (result.redirect === "/login") {
                try { await deviceKey(); } catch { /* Session was already revoked. */ }
            }
            location.replace(result.redirect);
        });
    }

    const preference = field("log-encryption");
    if (!preference) return;
    const mode = field("encryption-mode");
    const enabled = mode.elements.namedItem("enabled");
    const setup = field("encryption-setup");
    const status = field("encryption-status");
    const enrolled = preference.dataset.enrolled === "true";
    let enabling = false;
    mode.addEventListener("submit", (event) => {
        if (enrolled || !enabled.checked) return;
        event.preventDefault();
        enabling = true;
        setup.hidden = false;
        field("encryption-current").focus();
    });
    const change = field("encryption-change-password");
    if (change) change.onclick = () => {
        enabling = false;
        setup.hidden = false;
        field("encryption-current").focus();
    };
    const upgrade = field("encryption-upgrade");
    if (upgrade) upgrade.onclick = () => {
        enabling = enabled.checked;
        setup.hidden = false;
        field("encryption-current").focus();
    };

    async function useLegacyKey(input) {
        const hex = input.value.trim();
        if (!/^[0-9a-fA-F]{64}$/.test(hex)) throw new Error("Enter your previous encryption key.");
        const key = Uint8Array.from(hex.match(/../g), (pair) => Number.parseInt(pair, 16));
        const [record] = await request("/settings/data/encrypted-entries?max=1");
        if (record) {
            try {
                await crypto.subtle.decrypt({
                    name: "AES-GCM", iv: from64(record.nonce),
                    additionalData: encoder.encode("shinchoku-private-v1:" + record.external_id),
                }, await importKey(key), from64(record.ciphertext));
            } catch { throw new Error("The previous encryption key did not open the latest encrypted entry."); }
        }
        return key;
    }

    handle(setup, status, async () => {
        if (!window.crypto?.subtle) throw new Error("Encrypted logs require HTTPS or localhost.");
        const password = field("encryption-password").value;
        const size = encoder.encode(password).length;
        if (size < 12 || size > 1024) throw new Error("Use a password between 12 and 1024 bytes.");
        if (password !== field("encryption-confirm").value) throw new Error("The new passwords differ.");
        let raw;
        const current = field("encryption-current").value;
        if (current === password) throw new Error("Choose a different password.");
        let current_credential = current;
        if (enrolled) {
            const wrapped = await request(endpoint);
            const derived = await derive(current, wrapped.salt);
            try { raw = await unwrap(wrapped, derived, wrapped.salt); }
            catch { throw new Error("The current password could not open your logs."); }
            current_credential = derived.credential;
        } else {
            const legacy = field("encryption-legacy");
            raw = legacy ? await useLegacyKey(legacy) : random(32);
        }
        // Verify local storage before changing the server credential.
        await deviceKey("setup-test", null);
        const salt = to64(random(16));
        const nonce = random(12);
        const derived = await derive(password, salt);
        const ciphertext = await crypto.subtle.encrypt({
            name: "AES-GCM", iv: nonce, additionalData: aad(salt),
        }, derived.wrap, raw);
        const { id } = await request(endpoint, {
            method: "POST", headers: { "Content-Type": "application/json" },
            body: JSON.stringify({
                salt, nonce: to64(nonce), ciphertext: to64(ciphertext),
                credential: derived.credential, current_credential, enable: enabling || enabled.checked,
            }),
        });
        await deviceKey(id, await importKey(raw));
        const saved = new URL("/settings/data?saved=true#log-encryption", location.origin);
        if (location.href === saved.href) {
            location.reload();
        } else {
            location.replace(saved);
        }
    });
})();
