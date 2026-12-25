# Contract vnext

Frozen by the merge queue from v184 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- An optional `shows` on a template of `messaging.yaml`: the variables every text of it must show.
- Setting type `message_texts`; the tenant setting `messaging.texts` (default `{}`) and `messaging.text_max_length` (platform and
  pack; default 1000, 100 to 10000). `Message.text`: when it is set, an adapter sends it as it is instead of the pack's text.
  Reasons `messaging.text_unknown`, `text_empty`, `text_too_long`, `text_unknown_variable`, `text_lacks_variable` (422).

## Who must follow

- No pack has to change: an agency that words nothing sends the texts of its pack, as before.
