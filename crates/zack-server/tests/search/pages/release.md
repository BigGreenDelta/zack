# How we ship software

## Rhythm

We ship on Tuesdays and Thursdays before lunch, so that everybody is awake when something breaks. There is nothing on Fridays unless customers cannot work. A change that is finished waits for the next slot, and nobody is asked to hurry.

## From idea to customers

Every change has a second pair of eyes. The reviewer answers within one working day, even if the answer is "tomorrow". Keep a change below roughly four hundred lines, because beyond that people only pretend to read it. If it has to be bigger, walk the reviewer through it on a call.

After the merge, the new version runs for our own team first. If it survives a full day there, five percent of the customers get it, and everybody else follows twenty-four hours later. The switch for this is in the admin area under Rollout, and each step can be undone with one click.

## Going back

Rolling back takes about four minutes and needs no permission from anyone. Database changes must therefore work with the previous version as well. We add first, move the data, and remove the old column no earlier than two versions later.

## Tests

The whole suite has to finish in under ten minutes. When it gets slower, we stop and fix that first, since a slow suite is one that people skip. A test that fails at random is switched off the same day and repaired within the week. Its author is not the one to blame, but is the one to repair it.

## Old versions of the mobile app

We support the current app and everything published in the last nine months. Older ones show a friendly screen that asks for an update. Phones that cannot get the update any more keep working in the browser. About two percent of our users are in this group, and they are our most loyal ones.

## Telling people

Release notes are written for customers, not for us. One sentence for each change, with what they can do now that they could not do before. They are published at the same moment as the rollout to everybody. Larger changes are announced three weeks ahead, with a short film of under a minute.
