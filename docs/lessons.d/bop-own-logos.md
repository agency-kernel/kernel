# Findings: bo-own-logos

Same columns as [lessons.md](../lessons.md).

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| bop-logo-1 | A picture an agency uploads must be public before sign-in, while files have no public URL | Uploading shows nothing: only what a published setting names is public, by digest, under that agency's own path | server `brand_pictures` an_agency_shows_its_own_logos; mutations bop-logo-draft-seen-by-editors, -replaced-is-gone | 031 | enforced |
| bop-logo-2 | Taking unused uploads away could leave a version that cannot be restored | What a setting names by digest is kept while any value, draft or version names it, and naming takes turns with the clean-up | server `brand_pictures` a_version_finds_its_logo_again; uploading_and_naming_take_turns; mutations bop-logo-draft-kept, -version-kept, -published-kept, -upload-takes-its-turn, -naming-takes-its-turn | 031 | enforced |
| bop-logo-3 | Logos share a table with the files of records: a clean-up or a read that forgets whose row it is would delete or show a record's file | Two owners in one table: every statement names its owner, and a test puts the other owner's row beside | server `brand_pictures` a_records_file_is_no_logo; mutations bop-logo-records-files-stay, -records-files-unread, -records-files-unpublished | 031 | enforced |
| bop-logo-4 | A test that asked only for the status passed with the protection removed: two refusals share 413 | A refusal's test asserts its code, not only its status | mutation bop-logo-route-limit | 026 | reviewed |
