// WebAuthn steps of the login UI (passkey sign-in, second step with a passkey or U2F key, passkey registration) (the only script; CSP script-src 'self'). Reads its endpoints and the CSRF token from
// the page's JSON data block, converts WebAuthn options between base64url and ArrayBuffers, and posts the result.
(() => {
  const data = JSON.parse(document.getElementById('page-data').textContent);
  const b64 = (buf) => btoa(String.fromCharCode(...new Uint8Array(buf))).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
  const buf = (s) => Uint8Array.from(atob(s.replace(/-/g, '+').replace(/_/g, '/') + '==='.slice((s.length + 3) % 4)), (c) => c.charCodeAt(0));
  const post = (url, body) => fetch(url, { method: 'POST', credentials: 'same-origin',
    headers: { 'content-type': 'application/json', 'x-csrf-token': data.csrf }, body: JSON.stringify(body ?? {}) });
  const fail = (reason, text) => {
    let el = document.getElementById('refusal');
    if (!el) { el = document.createElement('div'); el.id = 'refusal'; el.className = 'refusal'; el.setAttribute('role', 'alert');
      document.getElementById('step-title').after(el); }
    el.dataset.reason = reason; el.textContent = text;
  };
  async function run() {
    const r = await post(data.options);
    const o = await r.json();
    if (!r.ok) return fail(o.code, o.text);
    const pk = o.options.publicKey;
    let cred;
    try {
      if (data.mode !== 'register') {
        pk.challenge = buf(pk.challenge);
        (pk.allowCredentials ?? []).forEach((c) => { c.id = buf(c.id); });
        const a = await navigator.credentials.get({ publicKey: pk });
        cred = { id: a.id, rawId: b64(a.rawId), type: a.type, response: { authenticatorData: b64(a.response.authenticatorData),
          clientDataJSON: b64(a.response.clientDataJSON), signature: b64(a.response.signature),
          userHandle: a.response.userHandle ? b64(a.response.userHandle) : null } };
      } else {
        pk.challenge = buf(pk.challenge); pk.user.id = buf(pk.user.id);
        (pk.excludeCredentials ?? []).forEach((c) => { c.id = buf(c.id); });
        const c = await navigator.credentials.create({ publicKey: pk });
        cred = { id: c.id, rawId: b64(c.rawId), type: c.type, response: { attestationObject: b64(c.response.attestationObject),
          clientDataJSON: b64(c.response.clientDataJSON) } };
      }
    } catch { return fail(data.failed.reason, data.failed.text); }
    const v = await post(data.verify, { credential: cred });
    const out = await v.json();
    if (!v.ok) return fail(out.code, out.text);
    window.location.assign(out.redirect);
  }
  document.getElementById('passkey-go').addEventListener('click', () => { run().catch(() => fail(data.failed.reason, data.failed.text)); });
})();
