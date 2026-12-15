# Contract vnext

Frozen by the merge queue from v58 or later (it numbers it when the branch lands). Changed: `surface.txt`.

## What changed

- `kernel_api::messaging::Message` gains `locale: Option<String>`: the reached Party's language (canonical BCP-47),
  read by the dispatcher from the pack's `recipient_locale`; `None` reads the pack's default language
  (x-locale-per-person).
- `manifest::MessagingFile` gains `recipient_locale: Option<RecipientLocale>` (`entity`, `party`, `field`): where a
  Party's language is kept, checked at load (a known entity, a uuid party field, a text locale field).

## Who must follow

- Code that builds a `Message` literal (channel adapters' tests, the conformance sample) adds `locale`; adapters that
  render text should read it. Packs need nothing: without `recipient_locale` every message reads the default language.
