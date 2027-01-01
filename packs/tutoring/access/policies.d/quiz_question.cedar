// ---- begin: the questions of a quiz (k-media-catalogue-fields) ----
// As the quizzes themselves (`members-see-media-items`): every member of the agency reads them, right answers
// included, for their device scores them. Managers write them, and nobody else until the agency gives it to its
// coordinators (offers.d/organisation.yaml).
@id("members-see-quiz-questions")
permit (principal, action == Action::"view", resource is QuizQuestion)
when { resource.tenant == principal.tenant };

@id("manager-quiz-questions")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit", Action::"create"], resource is QuizQuestion)
when { resource.tenant == principal.tenant };
// Support has no use for them: the rule for every member above does not reach it.
@id("support-has-no-quiz-questions")
forbid (principal in Role::"support_reader", action == Action::"view", resource is QuizQuestion);
// ---- end: the questions of a quiz ----
