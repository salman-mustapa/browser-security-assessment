<div align="center">

<img src="static/favicon.svg" alt="BSAP Logo" width="76" height="76" />

# Browser Security Assessment Platform (BSAP)

**Lightweight, self-hosted Rust web platform for authorized browser security assessments, permission hygiene evaluations, and security awareness exercises.**

[![Rust](https://img.shields.io/badge/Rust-1.89%2B-0F172A?logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Axum](https://img.shields.io/badge/Axum-0.8-1D4ED8)](https://github.com/tokio-rs/axum)
[![SQLite](https://img.shields.io/badge/SQLite-WAL%20%2B%20SQLx-0F766E?logo=sqlite&logoColor=white)](https://sqlite.org/)
[![Docker](https://img.shields.io/badge/Docker-Non--Root%20Read--Only-2496ED?logo=docker&logoColor=white)](https://www.docker.com/)
[![License: MIT](https://img.shields.io/badge/License-MIT-green.svg)](LICENSE)

*Single compiled Rust binary · Zero external DB or Node.js runtime · Real-time SSE dashboard · Transparent consent-first browser checks*

</div>

---

## Visual Overview

### Console & Participant Interface

<p align="center">
  <img src="docs/images/console-overview.svg" alt="BSAP Admin Console and Minimal Participant Interface" width="100%" />
</p>

### How It Works — End-to-End Workflow

<p align="center">
  <img src="docs/images/workflow.svg" alt="Authorized Assessment & Real-Time Monitoring Workflow" width="100%" />
</p>

### System Architecture

<p align="center">
  <img src="docs/images/architecture.svg" alt="BSAP Modular Monolith System Architecture" width="100%" />
</p>

---

## Why BSAP?

Security teams, blue teams, and authorized pentesters frequently need to evaluate how corporate or personal endpoints behave when a web application requests browser capabilities (User-Agent / client telemetry, Geolocation API, Camera MediaDevices API) — **without** deploying heavy multi-container stacks, external databases, PHP/Node runtimes, or opaque third-party SaaS tools.

BSAP is designed from the ground up as a **hardened, transparent, self-hosted Rust monolith**:

- **Zero External Infrastructure**: Compiles to a single binary backed by SQLite in `WAL` mode with automatic `SQLx` migrations. Runs at **~4 MB RAM** in a read-only, non-root Docker container.
- **Real-Time Without Page Reloads**: Persistent Tokio `broadcast` channels push Server-Sent Events (`/events/stream`) to HTMX partials, updating KPIs, active participant sessions, geolocation map pins, and event timelines live.
- **Strictly Transparent & Authorized**: Every participant session discloses what permissions are requested before invoking standard browser APIs. Live camera preview in the admin console is **strictly opt-in**, visibly badged (`LIVE · Camera Shared`), provides one-click **Stop Camera** controls for both participant and admin, and **never persists images or video** to disk or database.

---

## Core Capabilities

| Module | Capabilities |
| :--- | :--- |
| **Live Admin Dashboard** | Real-time SSE overview, active/disconnected session status, KPI metrics, browser & OS analytics, permission breakdown, and interactive Leaflet map separating **IP approximate** vs **authorized GPS** coordinates. |
| **Campaign CRUD & Lifecycle** | Create, view, edit, search, filter, archive, and permanently delete campaigns inside atomic database transactions (zero orphaned records) with full audit trails. |
| **Session Controls** | Cryptographically secure 256-bit URL tokens (`/a/<token>`), configurable **Session TTL**, reload-safe atomic **Max Distinct Visits**, per-campaign **Retention Override**, and instant single-session revocation. |
| **Minimal Participant Flow** | Clean, distraction-free participant view with clear disclosure, automatic capability checks after consent, `"Assessment in progress. Please wait..."` state, live `watchPosition()` GPS, local camera preview + Stop control, and optional post-completion `wa.me` WhatsApp redirect. |
| **Ephemeral Live Camera Preview** | Opt-in real-time admin camera preview using WebRTC signaling with an in-memory HTTPS frame relay fallback. Frames live strictly in RAM, expire immediately when stopped/disconnected, and return `403 Forbidden` without explicit participant authorization. |
| **Profile & Account Security** | Built-in **`/profile`** page to update your login username/email, display name, and Argon2id password directly from the web UI (rotating your password automatically revokes all other active sessions). |
| **Reporting & Auditability** | One-click **CSV** and **JSON** exports (global or per-campaign), immutable security audit logs, configurable data retention worker, and Role-Based Access Control (`admin`, `assessor`, `viewer`). |

---

## Understanding Session & Retention Fields

BSAP clearly separates **session access controls** from **data retention lifecycle**:

1. **Session TTL (hours)** *(e.g. `72` hours = 3 days)*
   Controls how long a participant's unique `/a/<token>` URL remains valid. Once expired, new access is rejected (`410 Gone`) and the session is marked `expired`, while collected historical records remain intact until retention expires.
2. **Max Visits** *(e.g. `3` visits)*
   Limits the number of **distinct browser visits** per session link. A per-session visit cookie ensures page reloads within the same visit do **not** burn visits, while atomic SQL guards (`WHERE visit_count < max_visits`) prevent concurrent requests from exceeding the limit.
3. **Retention Override (days)** *(optional; blank = Global Policy)*
   Overrides the global retention window (`DEFAULT_RETENTION_DAYS`) for a specific campaign. A background worker periodically purges records whose campaign retention age has elapsed without touching active sessions prematurely.

---

## Security Architecture

- **Password Security**: Argon2id hashing (`argon2`), strength validation (minimum 12 chars with upper, lower, digit), and brute-force lockout protection.
- **Session & CSRF Protection**: SHA-256 hashed 256-bit session tokens stored in SQLite, `HttpOnly` + `SameSite=Lax` + automatic `Secure` cookies over HTTPS, and constant-time CSRF token verification on all state-changing routes.
- **HTTP Hardening**: Strict Content-Security-Policy (self-hosted fonts, scripts, and CSS — zero third-party JS CDNs), `X-Frame-Options: DENY`, `X-Content-Type-Options: nosniff`, `Permissions-Policy`, HSTS over HTTPS, and `Referrer-Policy: no-referrer` on participant assessment pages.
- **Container Hardening**: Multi-stage Docker build (Debian slim runtime), non-root execution (`uid=10001`), `read_only: true`, `cap_drop: [ALL]`, `no-new-privileges: true`, 256 MB memory limit, and native `--healthcheck` probe.
- **Zero Media Persistence**: Camera frames are relayed exclusively in bounded in-memory buffers (`src/media_relay.rs`) and purged immediately on stop, completion, disconnect, or heartbeat timeout.

---

## Quick Start (Docker Compose)

### 1. Clone and Configure

```bash
git clone https://github.com/salman-mustapa/browser-security-assessment.git
cd browser-security-assessment
cp .env.example .env
```

Edit `.env` and set a strong `BOOTSTRAP_ADMIN_PASSWORD` and your `PUBLIC_BASE_URL` (for example `https://bsap.yourdomain.com` when running behind HTTPS):

```env
PUBLIC_BASE_URL=http://localhost:8844
BOOTSTRAP_ADMIN_EMAIL=admin@bsap.local
BOOTSTRAP_ADMIN_NAME=Security Administrator
BOOTSTRAP_ADMIN_PASSWORD=Replace-With-Strong-Password-2026!
TRUST_PROXY_HEADERS=true
```

### 2. Build and Run

```bash
docker compose build
docker compose up -d
```

Verify the container health:

```bash
docker compose ps
curl -s http://127.0.0.1:8844/healthz
# {"status":"ok","database":"ok"}
```

### 3. Sign In & Customize Credentials

1. Open **`http://localhost:8844/login`** (or your HTTPS domain).
2. Sign in with your `BOOTSTRAP_ADMIN_EMAIL` and `BOOTSTRAP_ADMIN_PASSWORD`.
3. Open **Profile & Security** (`/profile`) in the left navigation bar to update your login username/email, display name, or rotate your password directly from the web console.

---

## Deploying Behind HTTPS (Cloudflare Tunnel / Reverse Proxy)

> **Important Browser Requirement:** Modern browsers only enable `navigator.geolocation` and `navigator.mediaDevices.getUserMedia()` in a **Secure Context** (`https://` or `http://localhost`). For remote participants, always expose BSAP behind HTTPS.

### Option A: Cloudflare Zero Trust Tunnel (`cloudflared`)
1. Point your Cloudflare Tunnel hostname (e.g., `bsap.yourdomain.com`) to `http://127.0.0.1:8844`.
2. In `.env`, set:
   ```env
   PUBLIC_BASE_URL=https://bsap.yourdomain.com
   TRUST_PROXY_HEADERS=true
   COOKIE_SECURE=true
   ```
3. BSAP automatically reads `CF-Connecting-IP` / `X-Forwarded-For`, sets `Secure` session cookies + HSTS, and flushes SSE headers (`Cache-Control: no-cache, no-transform`, `X-Accel-Buffering: no`) so real-time updates stream immediately through Cloudflare.

### Option B: Nginx / Caddy Reverse Proxy
Ensure proxy buffering is disabled on `/events/stream` so SSE frames arrive instantaneously:

```nginx
location /events/stream {
    proxy_pass http://127.0.0.1:8844;
    proxy_http_version 1.1;
    proxy_set_header Connection "";
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    proxy_set_header X-Forwarded-Proto $scheme;
    proxy_buffering off;
    proxy_cache off;
    chunked_transfer_encoding off;
}
```

### Optional Offline IP Geolocation (GeoLite2)
To enrich IP-based approximate coordinates offline without external API calls, place MaxMind `GeoLite2-City.mmdb` (and optionally `GeoLite2-ASN.mmdb`) into the `bsap_data` volume at `/data/` and restart the container.

---

## Project Structure

```text
browser-security-assessment/
├── Cargo.toml                  # Rust dependencies & release profile
├── Dockerfile                  # Multi-stage Tailwind CLI + Rust + hardened Debian runtime
├── docker-compose.yml          # Production-ready container config (non-root, read-only)
├── migrations/                 # Sequential SQLx SQLite schema migrations
├── docs/images/                # Architecture, workflow, and UI visual references
├── static/
│   ├── favicon.svg             # Brand SVG favicon
│   ├── css/input.css           # Plus Jakarta Sans @font-face + Tailwind component tokens
│   ├── js/                     # assessment.js, app.js (SSE), map.js, admin_stream.js
│   └── vendor/                 # Self-hosted HTMX, Leaflet, Plus Jakarta Sans .woff2 fonts
├── templates/                  # Askama server-rendered HTML templates & HTMX partials
│   ├── base.html               # Responsive navigation rail, SSE status pill, export actions
│   ├── auth/                   # Login template
│   ├── profile/                # In-app username, display name & password management
│   ├── dashboard/              # Overview KPIs, active sessions table, live activity feed
│   ├── campaigns/              # Campaign CRUD, edit, search/filter, delete/archive modals
│   ├── sessions/               # Session detail, live camera preview, lifecycle timeline
│   ├── assess/                 # Minimal participant flow & expired/revoked state views
│   └── admin/                  # RBAC user management, retention policy, audit logs
├── src/
│   ├── config.rs               # Environment configuration loader
│   ├── db/                     # SQLx query modules (campaigns, sessions, users, telemetry...)
│   ├── domain/                 # Typed domain models & roles
│   ├── media_relay.rs          # Ephemeral in-memory WebRTC signal + frame relay hub
│   ├── security/               # Argon2id, CSRF, rate limiter, tokens, security headers
│   ├── services/               # Business logic, SSE event bus, heartbeat & retention workers
│   └── web/                    # Axum routers, extractors, Askama templates & HTTP handlers
└── tests/
    └── integration_security_tests.rs  # End-to-end HTTP, security, lifecycle & CRUD test suite
```

---

## Running Automated Tests

All security, authentication, RBAC, CSRF, SSE, heartbeat disconnect, distinct-visit, campaign CRUD/deletion, and profile management integration tests run inside Docker with zero host toolchain required:

```bash
docker build --target tester -t bsap:test .
docker rmi bsap:test
```

Or natively if you have Rust 1.89+ installed:

```bash
cargo test --test integration_security_tests
```

---

## Ethical Use & Scope Notice

BSAP is built strictly for **authorized browser security assessments, corporate security awareness programs, and controlled penetration testing engagements** with documented scope and participant consent.

- Do **not** deploy BSAP without explicit authorization from the system owner and participants.
- BSAP intentionally enforces browser permission dialogs, clear disclosure notices, explicit live-video opt-in, visible active indicators, and immediate teardown controls. It does not — and will not — include covert tracking, permission bypasses, or background surveillance features.

---

## Contributing

Contributions from security engineers, Rust developers, and pentesters are welcome!

1. Fork the repository and create a feature branch (`git checkout -b feature/your-improvement`).
2. Keep business logic cleanly separated from HTTP handlers and preserve zero-external-dependency runtime goals.
3. Add or update integration tests in `tests/integration_security_tests.rs`.
4. Verify all tests pass via `docker build --target tester .` before opening a Pull Request.

---

## License

Released under the [MIT License](LICENSE).
