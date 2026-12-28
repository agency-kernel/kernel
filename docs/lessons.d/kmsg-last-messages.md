# Findings: kmsg/last-messages (row f-notifications-all)

Same columns as docs/lessons.md; folded there at merge.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| gap-1 | A background check waited for staff who were never told: its text was written, and nothing sent it | Something that waits for a person tells that person when it starts to wait, and again only when it waits anew | `staff_who_may_decide_are_told_that_a_check_waits`, `a_held_message_asks_nobody_to_decide_a_decided_check`, `staff_are_told_of_a_renewal_and_of_a_check_sent_after_it_ran_out`; mutations `waiting-check-correction-no-news`, `waiting-check-sent-again`, `waiting-check-not-its-author`, `waiting-check-new-site`, `waiting-check-read-while-it-waits`, `waiting-check-not-once-decided`, `waiting-check-moved-once`, `waiting-check-renewed`, `waiting-check-after-it-ran-out` | 008 | enforced |
| gap-2 | A tutor has a window to say whether a video session took place, and nobody told them it had opened | A question goes only to who can answer it, and not once it is answered | `a_tutor_is_asked_whether_a_video_session_without_its_pupil_took_place`; mutations `confirm-by-video-only`, `confirm-not-once-answered` | 008 | enforced |
| gap-3 | A volunteer put on a session at a school heard nothing until it was cancelled | Whoever is put on something by another is told; the message tells nothing its reader could not open | `someone_put_on_a_session_on_site_is_told`; mutations `roster-not-a-pupil`, `roster-not-by-video`, `roster-not-a-meeting`, `roster-not-a-series`, `roster-not-oneself`, `roster-not-once-begun`, `roster-not-once-past` | 008 | enforced |
| gap-4 | Three messages had a text and no sender, and nothing said so | A text of the pack is sent by a step, or listed with what it waits for | `every_message_text_is_sent_or_says_what_it_waits_for`; mutations `text-nothing-sends`, `text-listed-yet-sent` | 008 | enforced |
