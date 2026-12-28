# Findings: kid/person-picture (k-person-picture, a person's own picture)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kid-pp-1 | A person's picture needed no new kernel path: a file field (ADR 031) already puts through the record's update, where the self edit lives, and gets through its masked read, where the summary lives. What decides who reads it is where the field is declared. | A field shown wherever a person's name is read is declared beside the name: not internal, in the blueprint's `summary`, and, if the person sets it, in `self_update`. Its test reads it as each kind of reader of the name and as one who reads no name. | `person_picture.rs` both tests; mutations `kid-picture-self-set`, `kid-picture-in-summary`, `kid-picture-read-as-the-record` | 031 | enforced |
| kid-pp-2 | The first pass found the picture writable by staff (in `update.fields` without `own_only`, against "the person sets it") and its webp type and 2 MB limit held by no test; ADR 031 still said a file needs `edit` and `view` (first pass of k-person-picture). | A field that is a person's own is `own_only`, as a background check's document is; every value a field declares (each type, the size) has a test that fails without it; an ADR that names the only way in is amended when a blueprint opens another. | `person_picture.rs`; mutations `kid-picture-own-only`, `kid-picture-webp`, `kid-picture-size`; ADR 031 decision 5 | 031 | enforced |
