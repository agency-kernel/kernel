# Findings: kvid/k-call-wasm-policy

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Mutations are entries of `tests/mutations.d/server-video.yaml` (`scripts/mutate.sh --only <id>`); each was run
on this branch: its test passed unmutated and failed with the protection removed, with the assertion named in
`fails_with`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kvb-1 | The call's background (row k-call-controls: blur, the agency's pictures) runs MediaPipe's person segmentation, which is WebAssembly. The pages' policy (`default-src 'self'`) refuses to compile any WebAssembly (measured in Chromium: "violates the following Content Security policy directive because 'unsafe-eval' is not an allowed source"), and the server sent `.wasm` as octet-stream, which the browser compiles only after a full download, not as it streams | With a video service configured, the pages' policy adds `script-src 'self' 'wasm-unsafe-eval'`: WebAssembly from the app's own files may be compiled, no JavaScript from text and no other script source is allowed. Without a video service the policy is unchanged. The server sends `.wasm` as `application/wasm` | unit `a_configured_video_service_is_the_only_connection_a_page_gains` (the policy per setup, none without video), `the_call_background_files_are_served_with_their_types`; `video_livekit` (the configured server's policy keeps its connections and gains the wasm part right after the closed policy); mutations `kvb-wasm-only-with-video`, `kvb-wasm-served-as-wasm`, `kvb-wasm-with-the-video-service`, and the CSP mutations `kmob-signin-csp-exact`, `kvl-csp-video-server-only`, `kvl-csp-from-the-configured-server` rerun on the rewritten policy | 040 | enforced |
