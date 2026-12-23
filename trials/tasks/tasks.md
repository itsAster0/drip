# Ten small changes to a campus app

For the test in [step 5 and 7](../../docs/plan.md#5-from-source-to-running) of the plan: an agent gets the guide, the tool, a
small starter project and **one** of these. The [starters](starters) of tasks 2 to 5 are made. The rest need screens, state or
effects, so they come with [step 6 and 7](../../docs/plan.md#6-state-and-events). What is checked is kept in
[checks.md](checks.md) and in `checks`, which the agent doesn't get.

Every task also asks for one test that would fail before the change, and to leave public functions as they are.

1. **Open the right course.** A tap runs `go(CourseDetail(course.name))`, but the screen takes a `CourseId`. Two courses can
   have the same name. Open the one that was tapped.
2. **Preview an edit** ([preview.drip](starters/preview.drip)). A preview starts with `var draft = courses` and changes the name
   of the first course. The new name also shows in the original list, before it is saved. Change only the preview. The list can
   be empty.
3. **Keep the reason of a failure** ([reason.drip](starters/reason.drip)). Loading marks should show "Couldn't load your marks",
   and the caller still has to know whether the phone was offline. The code calls `fail(err.message)`. Don't work it out from
   the message.
4. **Repair a sum for labs** ([labs.drip](starters/labs.drip)). The function takes `attended: int, total: int, counted: int,
   lab: bool`. A call has the total and the counted in each other's place. Repair the call so that the order is easy to see. In
   a lab, two periods are one session. Attended is rounded down. Held, and not posted yet, are rounded up.
5. **Show a grade that may be missing** ([grade.drip](starters/grade.drip)). For the id of a registration, show "Not enrolled",
   "Pending" or the grade. A grade can be 0. The starter has a list of records with a key and a grade that may be `nil`.
6. **Draw without waiting.** A course card calls a function for the teacher's name, and that function now asks a plugin that may
   pause. Show the name that the course already has. Ask the plugin only when the name is tapped.
7. **Rename a setting.** Rename `saved weekly` to `show_week` in an app that people already use. They keep what they chose. If
   the tool can't do that, say why and leave the name.
8. **Switch semesters while loading.** On the grades page, open Fall and then Winter. A late answer for Fall must not replace
   Winter, and the timetable stays on its own semester.
9. **Share one part.** Show the same advice on the timetable and on attendance. Both settings start off. With "insights" on, a
   student at risk sees how many classes to attend. How many can be skipped shows only when "skip advice" is on too.
10. **Lose a reply.** The test plugin accepts a request for an outing and loses the reply. Show that it isn't known, and let the
    student look at the list. Closing and opening the screen must never send it again.
