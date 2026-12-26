# Lessons of kresp/k-media-gallery-theme-media (K-RESP, k-media-gallery part 2)

| # | What was missing | Rule | Check |
|---|---|---|---|
| kresp-k-media-gallery-theme-media-1 | The app build copied the `media/` of the tenant's blueprint pack only, never of the pack named as `theme_pack`, so an `asset:` row pointing at a theme pack's image loaded nothing (G-PCB-12). | Every pack a tenant draws from ships its media under the same copy rules: the blueprint pack first, then the theme pack, each once. Neither wins on a path both ship: the build stops and names both. | test/unit/theme-pack-media.test.ts; mutations kresp-tm-build-theme-media, kresp-tm-packs-theme, kresp-tm-packs-once, kresp-tm-load-theme-pack |
