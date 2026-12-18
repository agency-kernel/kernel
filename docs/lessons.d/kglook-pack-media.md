# Findings: lane KG-LOOK, kglook/pack-media

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kglook-1 | kglook/pack-media (G-PCB-9): rows could address `asset:<path>` (D11 `https_or_asset`) and media@1 and media-card@1 load it from `assets/<path>`, but no build put a pack's files there, so a pack's backgrounds and videos never loaded; the server also sent video as octet-stream under nosniff | The app build copies `<pack>/media/` (read through the pack path guard) to `assets/` of the app: only paths a row may address, of a media type (images, video, audio, captions; never script, style, page or SVG, so no bundle name can be taken), only plain files inside the pack's media folder, at most 2000 files and 128 MiB, and a path a second pack ships is refused; the build stops on any refusal. The server serves each media type with its own content type | `test/unit/pack-media.test.ts`, `crates/server/src/ui.rs` `pack_media_types_are_served_as_media`; mutations `kglook-media-types-only`, `kglook-media-stays-inside`, `kglook-media-no-overwrite`, `kglook-media-build-stops` | 012 | enforced |
