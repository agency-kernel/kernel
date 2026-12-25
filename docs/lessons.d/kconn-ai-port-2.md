# Findings: kconn/ai-port-2

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Row c-ai-port part 2: Anthropic and Groq (`crates/adapter-ai-http`). Mutations in
`tests/mutations.d/adapter-ai-http.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| ai-3 | With one provider, a gate that asks any provider passes every test | A choice between providers is tested with two of them, each with a fake of its own | `the_key_and_the_question_go_to_the_chosen_provider_only`; mutation `ai-http-chosen-provider` | 037 | enforced |
| ai-4 | A provider can answer "200" and still give no answer: it declined, or used the whole length on its thinking. Both cost tokens | A call without a text for the person is refused, and what it used counts | `a_text_that_is_no_answer_is_not_shown_and_its_tokens_count`; mutations `ai-http-declined`, `ai-http-declined-counts`, `ai-http-thinking` | 010 | enforced |
| ai-5 | A provider's call is public, so any crate could ask without the gate's checks | What a provider takes (`Question`) can be made by the gate's crate only | compile-fail example on `adapter_ai::Question`; mutation `ai-only-the-gate-asks` | 010 | enforced |
