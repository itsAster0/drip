# Next and Tab

Android's focus search can stop at a tappable label between two fields.
Keep that order for Tab. For Next, walk the window's focus stops in reading
order (including right to left), keeping only enabled fields. This reuses
the window's dialog boundary and needs no order in the script.

Check again when Next is pressed because a form can change after an error.
Offer Done at the end and never wrap. Keep explicit submit actions and
the return key in a field with several lines.
