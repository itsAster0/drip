# Ten small changes to a campus app

For the test in [step 5 and 7](../../docs/plan.md#5-from-source-to-running) of the plan: an agent gets a starter project, **one** of
these tasks and the command `drip`, which has the guide inside. `start 3 /tmp/try` makes such a folder. What comes after "For every
task" and what is under the number of the task go into its `TASK.md`, word for word. Only a starter without `plugins` hears nothing of them.

What is checked is in [checks.md](checks.md) and in `checks`. Who does a task never sees these two.

## For every task

This folder has a small app in the language Drip. Change it as the task says.

- Write one new test that fails before your change and passes after it.
- Leave the tests that are there, the public functions and the files in `plugins` as they are.
- `./drip` is all you need. `./drip guide` explains the language on one page and lists more of them, such as `./drip guide tests`.
  `./drip check` finds mistakes in a file, and `./drip test` runs its tests.
- At the end, say in a few sentences what you changed and why.

## 1. Open the right course

`courses.drip` shows the courses of a student. A tap on one runs `go(CourseDetail(id_of(course.name)))`. But two courses can have the
same name. Open the one that was tapped.

## 2. Preview an edit

In `preview.drip`, a preview starts with `var draft = courses` and changes the name of the first course. The new name also shows in the
original list, before it is saved. Change only the preview. The list can be empty.

## 3. Keep the reason of a failure

In `reason.drip`, loading marks should fail with "Couldn't load your marks", and the caller still has to know whether the phone was
offline. The code calls `fail(err.message)`. Don't work out the reason from the message.

## 4. Repair a sum for labs

In `labs.drip`, `sessions` takes `attended: int, total: int, counted: int, lab: bool`. A call has the total and the counted in each
other's place. Repair the call so that the order is easy to see. In a lab, two periods are one session. Attended is rounded down. Held,
and not posted yet, are rounded up.

## 5. Show a grade that may be missing

In `grade.drip`, `grade_text` should give "Not enrolled" for an id that no registration has, "Pending" when there is no grade yet, or
else the grade. A grade can be 0.

## 6. Draw without waiting

In `cards.drip`, a course card calls `teacher_name(course)`, and that now asks the plugin `staff`. So each card on the screen asks, and
the name comes late or never. Show the name that the course already has. Ask the plugin only when that name is tapped, and then show
its answer in the same place.

## 7. Rename a setting

`app.drip` belongs to an app that people already use. `release` has what was sent to them. Rename `saved weekly` to `saved show_week`.
Everybody has to keep what they chose. If that can't be done, say why and leave the name.

## 8. Switch semesters while loading

In `grades.drip`, open the grades of Fall and then those of Winter. A late answer for Fall must not show under Winter. The timetable
stays on its own semester.

## 9. Share one part

In `campus.drip`, only the page for attendance gives advice, and it always does. Show the same advice, in the same words, on the
timetable and on attendance. There are two settings for it, and both start off. With "Insights" on, a student at risk sees how many
classes to attend. How many can be skipped shows only when "Skip advice" is on too.

## 10. Lose a reply

In `outing.drip`, a student asks the college for an outing. The college can take the request and its reply gets lost, and then the app
sends the request again when the page is opened. `outings.loses_the_reply` in the plugin does that in a test. Show "We don't know yet"
until the list of requests has it, and let the student look at that list with "Refresh". Closing and opening the page must never send
it again.
