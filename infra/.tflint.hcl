# tflint for infra/ (run by .github/workflows/infra.yml). The bundled terraform ruleset, recommended preset.
plugin "terraform" {
  enabled = true
  preset  = "recommended"
}
