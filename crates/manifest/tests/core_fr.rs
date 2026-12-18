//! G-UX-3: the core's reason texts, config labels and common fields have a French file (`packs/core/i18n/fr.yaml`).
//! Without it a French screen showed every refusal in English ("Someone else changed this record..."), whatever the
//! pack's own French. The embedded manifest serves these keys in French; English stays the fallback for an unknown
//! language. Completeness (every English key, same placeholders) is held by `i18n_complete.rs` and the loader.

#[test]
fn core_refusals_and_fields_read_french() {
    let m = manifest::tutoring();
    for (key, fr) in [
        (
            "reason.record.stale",
            "Quelqu'un d'autre a modifié cet enregistrement depuis que vous l'avez ouvert ; rechargez-le et refaites votre modification",
        ),
        ("reason.field.missing", "{field} est obligatoire"),
        ("reason.access.forbidden", "Vous ne pouvez pas faire cela"),
        ("field.common.status", "Statut"),
        ("config.tenant.time_zone", "Fuseau horaire par défaut"),
    ] {
        assert_eq!(
            m.label_in(key, Some("fr")),
            Some(fr),
            "core French text of {key}"
        );
        assert_eq!(
            m.label_in(key, Some("fr-CA")),
            Some(fr),
            "a French region reads French: {key}"
        );
    }
    assert_eq!(
        m.label_in("reason.field.missing", Some("de")),
        Some("{field} is required"),
        "an unknown language reads English"
    );
}
