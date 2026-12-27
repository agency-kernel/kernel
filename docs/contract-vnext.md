# Contract vnext

Frozen by the merge queue from v255 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `background_check.change_site` (`site_id`), landed earlier and not said then: the tutor sends their check to another site
  they tutor at; it is to check again there. The site it is already at is refused (409 `background_check.same_site`).
  Manifest: `Field.ref_member` also counts on a `subject_only` command, not only on a create.
- `background_check.document_file`: the document itself, where the agency asks for it (setting
  `background_check.ask_document_file`, on by default). The tutor alone uploads or takes back the file, through
  `/v1/files/background_check/{id}/document_file`, while the check waits; staff in scope download it. A decision or
  `resubmit` deletes it, and so do 7 days without a decision. `document_file_at` is when it was sent.
- Manifest: `file.stamp` (optional) names a timestamp the kernel sets at each upload; a command's `clears_files`
  (optional) lists file fields it empties, bytes included.
- Manifest: an automation's `always_runs` (optional): `automations.paused` and `automations.shadow` may not name it (422
  `config.flow_always_runs`), and its runs do not read them. The deletion after 7 days is one.

## Who must follow

Nobody has to.
