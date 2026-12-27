# Findings: kconn/ai-more

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables
there. Rows c-ai-openai and c-ai-gemini. Mutations in `tests/mutations.d/adapter-ai-http.yaml`.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| ai-6 | One provider takes the model as a part of the address: a model typed as `../files` would call something else with the agency's key | A setting that becomes a part of an address is checked as a plain name before the request | `what_gemini_is_asked_and_only_of_a_plain_model_name`; mutation `ai-http-gemini-model-name` | 037 | enforced |
| ai-7 | The same status means different things: an unknown key is a 401 for three providers and a 400 for the fourth, which would have read as a bad question and left the connection green | Each provider's answer to a wrong key is a test case of its own | `each_refusal`; mutation `ai-http-gemini-key` | 037 | enforced |
| ai-8 | One time limit of two minutes for the whole exchange: a provider that is not there kept the person waiting, and the question that never left used up the agency's tokens (email-7, for AI) | A shorter limit for the connection; past it nothing left and nothing counts | `a_question_that_never_left_costs_nothing`; mutations `ai-http-hung-connect`, `ai-http-never-left` | 037 | enforced |
| ai-9 | Every count of one provider had a default of zero, because it leaves a zero out: an answer that said nothing of its use was shown and cost nothing, so the month's limit did not hold | A count may default only where nothing was written; a text without its count is a lost answer, and all that was held counts | `an_answer_that_says_not_what_it_used_is_lost`, `a_question_cut_on_its_way_counts_in_full`; mutations `ai-http-gemini-uncounted`, `ai-http-cut-counts` | 037 | enforced |
