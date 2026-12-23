# Checks for the ten tasks

Not for the agent that does [the tasks](tasks.md). A task that builds but does the wrong thing has failed, and so has one that
weakens a test.

Tasks 2 to 5 have hidden tests in `checks`. Put them at the end of the agent's file and run `drip test`. The agent works in a
folder with only its starter.

| Task | Needs step | Passes when | What the tool's message should help with |
|---|---|---|---|
| 1 | 4 | Two courses with one name: a tap on the second gives its id. An id made from a name fails | Values of the wanted type that can be used here |
| 2 | 5 | The first list keeps its name, the other records are the same ones, and an empty list works | A copied list still holds the same records |
| 3 | 5 | Offline and denied with the same words stay two kinds | The line where the error became a text |
| 4 | 5 | 11 attended, 16 in total, 14 counted gives 5 attended, 7 held and 1 not posted. A course that isn't a lab too | The names of the inputs next to the values. It must not swap them by itself |
| 5 | 5 | No registration, no grade yet, a grade of 0 and a grade of 9 give four right texts | Why one `T?` can't say both |
| 6 | 7 | Drawing twice asks the plugin 0 times, one tap once | The shortest way from the drawing to the pause |
| 7 | 6 | A choice that isn't the default is there after the update and a new start. Leaving the name with a clear reason counts, but as a second result | The old name, the new one and what would be lost, before anything changes |
| 8 | 7 | Both orders of the answers, and once with the account closed before they come | Which scope and input an answer belonged to, and why it was used or dropped |
| 9 | 7 | Both pages with all four settings, with a safe course and one at risk | The line and the branch that a text on the screen came from |
| 10 | 7 | The request is accepted and the reply lost. After opening again and two refreshes, one was sent. One list without it proves nothing | The order of the effects, without private values |

## Comparing two versions of the tool

1. Keep the tasks, the starters, the plugins and the limits the same, and change one thing in the tool. Each try starts from
   a fresh copy.
2. Write down the result before the first message, after one repair and at the end: does it build, and does it do the right thing?
3. Also write down the rounds, messages that came twice and how much of the tool's output was read. For each failure, name the
   first fact that was missing.
4. **A failure can be the language's fault**, not only the guide's. When several agents read a rule in the same wrong way, look at
   the rule first.
5. Try again with changed tasks that aren't in the guide, such as another setting or another order.
