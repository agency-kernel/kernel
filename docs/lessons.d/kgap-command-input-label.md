# Findings: kgap/command-input-label (k-command-input-label, G-PCW-31)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kgap-command-input-label-1 | A command form's input named as a reference field of the record (a pair's manager, asked by `change_referent`) was filled with the field's value, but its metadata came from the input's declaration alone, without the field's `label_column`, so the picker opened on a bare id | An input named as a field of the record that writes the same reference takes that field's `label_column`; one of another target or of no field takes none | `an input named as a reference field of the record opens on its label (G-PCW-31)`; e2e `COMMAND INPUT LABEL web/native`; mutations `kgap-input-label-column`, `kgap-input-label-ref` | 035 | enforced |
