import Drip

/-! Prints what the theorems rest on. `check` reads it. -/

#print axioms Drip.step_good
#print axioms Drip.after_good
#print axioms Drip.run_good
#print axioms Drip.never_wrong
#print axioms Drip.set_holds
#print axioms Drip.results_good
#print axioms Drip.Live.state_is_history
#print axioms Drip.Live.undo_leaves_others
#print axioms Drip.Live.changes_own
#print axioms Drip.Live.reads_own
#print axioms Drip.Live.late_answer
#print axioms Drip.Live.answered
#print axioms Drip.Live.closed_answer
#print axioms Drip.Live.closed_stays
#print axioms Drip.Live.code_there
#print axioms Drip.Live.same_code
#print axioms Drip.Live.two_versions
#print axioms Drip.Live.old_code_is_used
#print axioms Drip.Live.versions_agree
#print axioms Drip.Live.one_run
#print axioms Drip.Live.cleanup_unseen
#print axioms Drip.Live.Cases.all_loses
#print axioms Drip.Live.Cases.mine_leaves
#print axioms Drip.Live.Cases.same_forgets
#print axioms Drip.Live.Cases.many_notes
#print axioms Drip.Live.Cases.bug_after_pause
#print axioms Drip.Live.Cases.not_followed
#print axioms Drip.Live.Cases.notes_are_roots
#print axioms Drip.Live.Cases.answer_twice
#print axioms Drip.Live.Cases.type_waits
#print axioms Drip.Live.Cases.type_now
#print axioms Drip.Live.Cases.compare_code
#print axioms Drip.Live.Cases.third_version
#print axioms Drip.Live.Cases.old_fetch
#print axioms Drip.Live.Cases.fetch_again
#print axioms Drip.Live.Cases.removed_state
#print axioms Drip.Live.Cases.stopped_stays
#print axioms Drip.Live.Cases.single_joins
#print axioms Drip.Live.Cases.single_waits
#print axioms Drip.Live.Cases.waits_for_itself
#print axioms Drip.Live.Cases.close_own
#print axioms Drip.Live.Cases.record_outlives
