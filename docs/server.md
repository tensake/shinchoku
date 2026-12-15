# Server setup

## Administration

The initial account is named `admin`. Keep startup logs private because the initial password is printed once. Administration can create learner accounts, inspect their totals and recent activity, or permanently delete an account and its events. The bootstrap administrator cannot be deleted. Give the learner their temporary password through a private channel. Shinchoku requires them to replace it before using dashboard or API features.

To recover the bootstrap account, set `UNSECURE_ADMIN_RECOVERY_PASSWORD` to a high-entropy password and restart the server. Sign in as `admin` with that password, enter it as the current password, and choose a different new password. Recovery credentials are restricted to account identification and password replacement. Remove the environment variable and restart once recovery is complete. Password changes revoke all web sessions and replace the password used for Basic Auth.

### Server configuration

Set these variables in the process environment or in `.env` in the server's working directory. Process environment values take precedence.

| Environment variable | Default | Purpose |
| --- | --- | --- |
| `DATABASE_URL` | Required | PostgreSQL connection string. The server runs migrations at startup. |
| `BIND_ADDR` | `127.0.0.1:1040` | Server listen address |
| `PUBLIC_ORIGIN` | `http://localhost:1040` | Exact browser origin, without a path. When a different bind port is configured, the default origin uses that port. |
| `TRUSTED_PROXY_IP` | Unset | Actual IP of a trusted reverse proxy. Required for an HTTPS public origin. |
| `UNSECURE_ADMIN_RECOVERY_PASSWORD` | Unset | Temporary bootstrap administrator recovery password with 12 to 1024 bytes |
| `RUST_LOG` | `info` | Server logging filter |
| `TOKIO_WORKER_THREADS` | `2` | Number of async runtime workers. Increasing this can increase per-thread memory use. |

Plain HTTP is for loopback development. On a browser using `127.0.0.1` instead of `localhost`, set `PUBLIC_ORIGIN` to the matching loopback origin.

For remote access, terminate TLS at your reverse proxy, set `PUBLIC_ORIGIN` to the HTTPS URL and `TRUSTED_PROXY_IP` to the address Shinchoku sees as the peer. The proxy must replace incoming `X-Real-IP` and `X-Forwarded-Proto` headers. Keep the upstream listener private. For a local nginx proxy:

```nginx
location / {
    proxy_pass http://127.0.0.1:1040;
    proxy_set_header Host $host;
    proxy_set_header X-Real-IP $remote_addr;
    proxy_set_header X-Forwarded-Proto $scheme;
}
```

If PostgreSQL runs on a different host, configure encrypted database transport with server certificate verification. Back up the PostgreSQL database for disaster recovery.

The service uses salted Argon2id password hashes and TLS to protect credentials in transit. Basic Auth requires the server to receive the supplied password for verification. The browser uses a seven-day HttpOnly, SameSite=Strict session cookie and requires same-origin browser mutations. HTTPS sessions also use Secure cookies. After ten failed credential checks from an IP within five hours, further credential checks from that IP receive HTTP 429 until a failure leaves the window. Reverse proxies must supply the verified client IP to avoid sharing a limit across all users.

### Memory and temporary storage

Build with `cargo build --locked --release` and run `target/release/shinchoku` directly. On Linux, check `VmRSS` (current) and `VmHWM` (peak) in `/proc/<pid>/status` for the Shinchoku process. PostgreSQL and the filesystem cache can also contribute to a container or service's memory usage.

Each password hash or verification uses about 19 MiB of working memory with the default Argon2id parameters. Shinchoku runs one at a time, so simultaneous sign-ins and Basic Auth requests can queue. Large transfers and concurrent requests can still raise peak memory above the normal working set.

Watch Together streams larger mined cards from private temporary files. They are removed when the events leave room history and any responses using them finish. Backups also use temporary storage. On Linux, set `TMPDIR` to a writable, disk-backed directory private to the service if `/tmp` is RAM-backed. Allow space for active rooms (up to 128 MiB of retained payload per room) and concurrent downloads.
