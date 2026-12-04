#!/usr/bin/env python3
"""The demo machine's local pages (tools/demo/README.md), standard library only, on loopback:

- /messages: every mail and SMS the capture channels "sent", per seeded tenant, newest first, refreshed every few
  seconds, each as the text its recipient reads (its template in `--locale`, French by default; the key when the
  pack has no text for it), next to its template key. Nothing is delivered anywhere: a test tenant's channels
  capture (ADR 023).
- the outbox pump: the seeded API runs no worker, so due timers and the messages they queue are run here every
  `--pump` seconds (POST /test/timers/run per tenant), as the worker role would; /messages also has the button.
- /video: the sessions of each tenant with a join link per participant, and /video/join, a fake video room whose
  Join button marks presence through the normalised provider webhook (POST /test/webhooks/joined).

    tools/demo/pages.py --api http://127.0.0.1:8090 --seeded target/demo/seeded.json --listen 127.0.0.1:8091
    tools/demo/pages.py --warm --api ... --seeded ...    # one read per member, then exit (the reset's warm-up)

It talks only to the API it is given, never through a proxy. Names shown are the seed's member and record keys, so
the pages say nothing about any real agency.
"""
from __future__ import annotations

import argparse
import html
import json
import sys
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from datetime import datetime, timezone
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

# Local calls only: never through a proxy, whatever the environment says.
OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))
TIMEOUT = 10
# The member whose token the pages use per tenant, first found: one with the test API role in the seeds, else any.
PREFERRED = ("admin", "manager", "coordinator", "planner")


class Api:
    def __init__(self, base: str, seeded_path: str, locale: str = "fr"):
        self.base = base.rstrip("/")
        # The language captured messages are read in (no recipient locale is stored yet).
        self.locale = locale
        with open(seeded_path, encoding="utf-8") as f:
            self.tenants: dict = json.load(f)
        # uuid -> "tenant/key", to show seed keys instead of ids.
        self.names: dict[str, str] = {}
        for key, t in self.tenants.items():
            for k, v in t.get("ids", {}).items():
                self.names.setdefault(v, k)

    def token(self, tenant: str) -> str:
        tokens = self.tenants[tenant]["tokens"]
        for k in PREFERRED:
            if k in tokens:
                return tokens[k]
        return next(iter(tokens.values()))

    def call(self, tenant: str, method: str, path: str, body=None, token: str | None = None):
        data = None if body is None else json.dumps(body).encode()
        req = urllib.request.Request(self.base + path, data=data, method=method)
        req.add_header("authorization", f"Bearer {token or self.token(tenant)}")
        if data is not None:
            req.add_header("content-type", "application/json")
        try:
            with OPENER.open(req, timeout=TIMEOUT) as r:
                raw = r.read()
                return r.status, (json.loads(raw) if raw else {})
        except urllib.error.HTTPError as e:
            raw = e.read()
            try:
                return e.code, json.loads(raw)
            except ValueError:
                return e.code, {"code": raw.decode(errors="replace")[:200]}

    def name(self, uuid) -> str:
        return self.names.get(str(uuid), str(uuid)) if uuid else ""

    def pump(self) -> dict:
        """Runs due timers and sends queued messages for every tenant (what the worker role does)."""
        out = {}
        for t in self.tenants:
            st, j = self.call(t, "POST", "/test/timers/run", {})
            out[t] = j if st == 200 else {"error": st, **j}
        return out

    def warm(self) -> int:
        """One read per member token (first requests fill the kernel's per-tenant caches); the number of reads."""
        n = 0
        for t, v in self.tenants.items():
            for tok in v["tokens"].values():
                self.call(t, "GET", "/v1/occurrences?limit=20", token=tok)
                n += 1
        return n


def page(title: str, body: str, refresh: int | None = None) -> bytes:
    meta = f'<meta http-equiv="refresh" content="{refresh}">' if refresh else ""
    return f"""<!doctype html><html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">{meta}<title>{html.escape(title)}</title>
<style>
:root {{ color-scheme: light dark; --line: #8884; --muted: #888; }}
body {{ font: 15px/1.45 system-ui, sans-serif; margin: 0 auto; max-width: 1100px; padding: 16px; }}
nav a {{ margin-right: 16px; }} table {{ border-collapse: collapse; width: 100%; margin: 8px 0 24px; }}
th, td {{ border-bottom: 1px solid var(--line); padding: 6px 8px; text-align: left; vertical-align: top; }}
th {{ font-weight: 600; }} .muted {{ color: var(--muted); }} code {{ font-size: 13px; }}
.tag {{ border: 1px solid var(--line); border-radius: 4px; padding: 0 6px; font-size: 13px; }}
.room {{ border: 1px solid var(--line); border-radius: 8px; padding: 24px; text-align: center; margin: 24px 0; }}
button {{ font: inherit; padding: 6px 14px; cursor: pointer; }}
</style></head><body><nav><a href="/">Demo</a><a href="/messages">Messages</a><a href="/video">Video</a></nav>
<h1>{html.escape(title)}</h1>{body}</body></html>""".encode()


def esc(v) -> str:
    return html.escape("" if v is None else str(v))


class Handler(BaseHTTPRequestHandler):
    api: Api

    def log_message(self, fmt, *args):
        sys.stderr.write("[pages] " + fmt % args + "\n")

    def send(self, status: int, body: bytes, ctype="text/html; charset=utf-8"):
        self.send_response(status)
        self.send_header("content-type", ctype)
        self.send_header("content-length", str(len(body)))
        self.send_header("cache-control", "no-store")
        self.end_headers()
        self.wfile.write(body)

    def redirect(self, to: str):
        self.send_response(303)
        self.send_header("location", to)
        self.end_headers()

    def form(self) -> dict:
        n = int(self.headers.get("content-length") or 0)
        return {k: v[0] for k, v in urllib.parse.parse_qs(self.rfile.read(n).decode()).items()}

    def do_GET(self):
        u = urllib.parse.urlparse(self.path)
        q = {k: v[0] for k, v in urllib.parse.parse_qs(u.query).items()}
        if u.path == "/":
            return self.send(200, page("Demo machine", self.index()))
        if u.path == "/messages":
            return self.send(200, page("Messages sent", self.messages(), refresh=3))
        if u.path == "/messages.json":
            return self.send(200, json.dumps(self.captured()).encode(), "application/json")
        if u.path == "/video":
            return self.send(200, page("Video sessions", self.video()))
        if u.path == "/video/join":
            return self.send(200, page("Video room", self.room(q)))
        self.send(404, page("Not found", "<p>No such page.</p>"))

    def do_POST(self):
        u = urllib.parse.urlparse(self.path)
        if u.path == "/pump":
            self.api.pump()
            return self.redirect("/messages")
        if u.path == "/video/join":
            f = self.form()
            st, j = self.api.call(f["tenant"], "POST", "/test/webhooks/joined", {
                "occurrence_id": f["occurrence"], "party_id": f["party"],
                "at": datetime.now(timezone.utc).isoformat(),
            })
            q = urllib.parse.urlencode({**f, "result": "joined" if st == 200 else j.get("code", st)})
            return self.redirect(f"/video/join?{q}")
        self.send(404, page("Not found", "<p>No such page.</p>"))

    def index(self) -> str:
        rows = "".join(
            f"<tr><td>{esc(k)}</td><td><code>{esc(t['tenant'])}</code></td><td>{len(t['tokens'])}</td></tr>"
            for k, t in self.api.tenants.items()
        )
        return f"""<p>Local pages of the demo: nothing here reaches the internet.</p>
<ul><li><a href="/messages">Messages</a>: what the channels captured instead of sending.</li>
<li><a href="/video">Video</a>: fake video rooms that mark presence.</li></ul>
<table><tr><th>Seeded tenant</th><th>Id</th><th>Members with a token</th></tr>{rows}</table>"""

    def captured(self) -> dict:
        out = {}
        for t in self.api.tenants:
            q = urllib.parse.urlencode({"locale": self.api.locale})
            st, j = self.api.call(t, "GET", f"/test/messages?{q}")
            out[t] = j.get("items", []) if st == 200 else {"error": st, **j}
        return out

    def messages(self) -> str:
        parts = ['<form method="post" action="/pump"><button>Send due messages now</button> '
                 '<span class="muted">(the pages also do this every few seconds, as the worker would)</span></form>']
        for t, items in self.captured().items():
            parts.append(f"<h2>{esc(t)}</h2>")
            if isinstance(items, dict):
                parts.append(f"<p>Could not read: <code>{esc(items)}</code></p>")
                continue
            if not items:
                parts.append('<p class="muted">Nothing sent yet.</p>')
                continue
            rows = "".join(
                f"<tr><td><span class='tag'>{esc(m.get('channel'))}</span></td>"
                f"<td>{esc(self.api.name(m.get('to')))}<br><span class='muted'>{esc(m.get('address'))}</span></td>"
                f"<td>{esc(m.get('text') or m.get('template'))}<br><span class='muted'>{esc(m.get('template'))} · "
                f"{esc(m.get('variant'))} · {esc(m.get('audience'))}</span></td>"
                f"<td><code>{esc(json.dumps(m.get('params'), ensure_ascii=False))}</code></td>"
                f"<td>{esc(self.api.name(m.get('record')))}</td></tr>"
                for m in reversed(items)
            )
            parts.append("<table><tr><th>Channel</th><th>To</th><th>Message</th><th>Values</th><th>About</th></tr>"
                         f"{rows}</table>")
        return "".join(parts)

    def video(self) -> str:
        parts = []
        for t in self.api.tenants:
            st, j = self.api.call(t, "GET", "/v1/occurrences?limit=50")
            parts.append(f"<h2>{esc(t)}</h2>")
            if st != 200:
                parts.append(f"<p>Could not read: <code>{esc(j)}</code></p>")
                continue
            rows = []
            for o in j.get("items", []):
                people = [(r, o.get(f)) for r, f in (("provider", "provider_id"), ("beneficiary", "beneficiary_id"),
                                                     ("substitute", "substitute_id")) if o.get(f)]
                links = " ".join(
                    f"<a href='/video/join?{urllib.parse.urlencode({'tenant': t, 'occurrence': o['id'], 'party': p})}'>"
                    f"join as {esc(self.api.name(p))}</a> <span class='muted'>({r})</span>"
                    for r, p in people
                )
                rows.append(f"<tr><td>{esc(o.get('local_start') or o.get('starts_at'))}</td><td>{esc(o.get('title'))}"
                            f"<br><span class='muted'>{esc(o.get('kind'))} · {esc(o.get('status'))}</span></td>"
                            f"<td>{links or '<span class=muted>no participants</span>'}</td></tr>")
            parts.append("<table><tr><th>Starts</th><th>Session</th><th>Join</th></tr>" + "".join(rows) + "</table>"
                         if rows else '<p class="muted">No sessions.</p>')
        return "".join(parts)

    def room(self, q: dict) -> str:
        need = ("tenant", "occurrence", "party")
        if any(k not in q for k in need) or q["tenant"] not in self.api.tenants:
            return "<p>This link needs a tenant, a session and a participant: open it from <a href='/video'>Video</a>.</p>"
        result = q.get("result")
        status = ""
        if result == "joined":
            status = "<p><strong>You are in the room.</strong> Presence was recorded for this session.</p>"
        elif result:
            status = f"<p>The platform refused the join: <code>{esc(result)}</code></p>"
        hidden = "".join(f"<input type='hidden' name='{k}' value='{esc(q[k])}'>" for k in need)
        return f"""<div class="room"><p class="muted">Fake video room. No camera, no microphone, no provider.</p>
<p>Session <code>{esc(self.api.name(q['occurrence']))}</code>, participant <strong>{esc(self.api.name(q['party']))}</strong></p>
{status}<form method="post" action="/video/join">{hidden}<button>Join</button></form></div>"""


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--api", default="http://127.0.0.1:8090")
    ap.add_argument("--seeded", default="target/demo/seeded.json")
    ap.add_argument("--listen", default="127.0.0.1:8091")
    ap.add_argument("--pump", type=float, default=5, help="seconds between outbox rounds (0: only the button)")
    ap.add_argument("--warm", action="store_true", help="one read per member, then exit")
    ap.add_argument("--locale", default="fr", help="language the captured messages are shown in (BCP-47)")
    a = ap.parse_args()
    api = Api(a.api, a.seeded, a.locale)
    if a.warm:
        t = time.monotonic()
        n = api.warm()
        print(f"[pages] warmed {n} member(s) in {time.monotonic() - t:.1f} s", file=sys.stderr)
        return 0
    if a.pump > 0:
        def loop():
            while True:
                time.sleep(a.pump)
                try:
                    api.pump()
                except Exception as e:  # keep pumping: the API may be restarting
                    print(f"[pages] pump: {e}", file=sys.stderr)
        threading.Thread(target=loop, daemon=True).start()
    host, port = a.listen.rsplit(":", 1)
    Handler.api = api
    srv = ThreadingHTTPServer((host, int(port)), Handler)
    print(f"[pages] http://{a.listen}/ (API {a.api})", file=sys.stderr)
    srv.serve_forever()
    return 0


if __name__ == "__main__":
    sys.exit(main())
