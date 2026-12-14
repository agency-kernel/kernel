#!/usr/bin/env python3
"""The demo machine's fake join page (G11), standard library only, on loopback.

A session's join action in the app asks the API for the room link (GET /v1/occurrences/{id}/join). The demo machine
has no video provider, so for a test tenant the API answers a link here (it runs with AP_DEMO_JOIN_URL set to this
page's /join): `/join?tenant=<tenant id>&session=<occurrence id>&party=<the participant's id>`. The page is a fake
room whose Join button marks presence through the normalised provider webhook (POST /test/webhooks/joined), as the
pages' /video/join does for links picked by hand.

    tools/demo/join.py --api http://127.0.0.1:8090 --seeded target/demo/seeded.json --listen 127.0.0.1:8092

It talks only to the API it is given, never through a proxy (pages.py's client). It names sessions and people by the
seed's keys, so the page says nothing about any real agency.
"""
from __future__ import annotations

import argparse
import sys
import urllib.parse
from datetime import datetime, timezone
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from pages import Api, esc, page  # noqa: E402

NEED = ("tenant", "session", "party")


def tenant_key(api: Api, tenant_id: str) -> str | None:
    """The seed key of the tenant whose id the link carries (the API knows ids, the seed file keys)."""
    return next((k for k, t in api.tenants.items() if str(t.get("tenant")) == tenant_id), None)


class Handler(BaseHTTPRequestHandler):
    api: Api

    def log_message(self, fmt, *args):
        pass

    def send(self, status: int, body: bytes):
        self.send_response(status)
        self.send_header("content-type", "text/html; charset=utf-8")
        self.send_header("content-length", str(len(body)))
        self.send_header("cache-control", "no-store")
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        u = urllib.parse.urlparse(self.path)
        if u.path != "/join":
            return self.send(404, page("Not found", "<p>No such page.</p>"))
        q = {k: v[0] for k, v in urllib.parse.parse_qs(u.query).items()}
        self.send(200, page("Video room", self.room(q)))

    def do_POST(self):
        u = urllib.parse.urlparse(self.path)
        if u.path != "/join":
            return self.send(404, page("Not found", "<p>No such page.</p>"))
        n = int(self.headers.get("content-length") or 0)
        f = {k: v[0] for k, v in urllib.parse.parse_qs(self.rfile.read(n).decode()).items()}
        key = tenant_key(self.api, f.get("tenant", ""))
        if key is None or any(k not in f for k in NEED):
            return self.send(400, page("Video room", "<p>This link needs a tenant, a session and a participant.</p>"))
        st, j = self.api.call(key, "POST", "/test/webhooks/joined", {
            "occurrence_id": f["session"], "party_id": f["party"], "at": datetime.now(timezone.utc).isoformat(),
        })
        q = urllib.parse.urlencode({**{k: f[k] for k in NEED}, "result": "joined" if st == 200 else j.get("code", st)})
        self.send_response(303)
        self.send_header("location", f"/join?{q}")
        self.end_headers()

    def room(self, q: dict) -> str:
        key = tenant_key(self.api, q.get("tenant", ""))
        if key is None or any(k not in q for k in NEED):
            return "<p>This link needs a tenant, a session and a participant: open it from the session in the app.</p>"
        result = q.get("result")
        status = ""
        if result == "joined":
            status = "<p><strong>You are in the room.</strong> Presence was recorded for this session.</p>"
        elif result:
            status = f"<p>The platform refused the join: <code>{esc(result)}</code></p>"
        hidden = "".join(f"<input type='hidden' name='{k}' value='{esc(q[k])}'>" for k in NEED)
        return f"""<div class="room"><p class="muted">Fake video room. No camera, no microphone, no provider.</p>
<p>Agency <code>{esc(key)}</code>, session <code>{esc(self.api.name(q['session']))}</code>, participant
<strong>{esc(self.api.name(q['party']))}</strong></p>
{status}<form method="post" action="/join">{hidden}<button>Join</button></form></div>"""


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--api", default="http://127.0.0.1:8090")
    ap.add_argument("--seeded", default="target/demo/seeded.json")
    ap.add_argument("--listen", default="127.0.0.1:8092")
    a = ap.parse_args()
    Handler.api = Api(a.api, a.seeded)
    host, port = a.listen.rsplit(":", 1)
    srv = ThreadingHTTPServer((host, int(port)), Handler)
    print(f"[join] http://{a.listen}/join", file=sys.stderr)
    try:
        srv.serve_forever()
    except KeyboardInterrupt:
        pass
    return 0


if __name__ == "__main__":
    sys.exit(main())
