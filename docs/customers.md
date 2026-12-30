# Customers

A customer is a firm with its people, or a person without a firm. Zack shows for each one where things stand, what was said and what comes next.

**Add one.** Open **Customers** in the sidebar, or press <kbd>G</kbd> <kbd>C</kbd>. Press <kbd>N</kbd> and type one line: `Example GmbH, Anna Berg, anna@example.com`. If somebody with this address is there already, Zack says so.

**See where they stand.** Every customer is in a stage: Lead, Talking, Offer, Won or Lost. Drag it to the next one, as a list or as a board. With the "⋯" beside the name of a stage, an admin renames it, adds one or removes it.

**Write down what was said.** Open a customer and write in the box at the bottom. In front of it, choose whether it was a note, a call, a call that nobody took, or a meeting.

**Say what comes next.** Type it into the line that appears below, such as `Send the offer on Friday`. That makes an ordinary [issue](issues.md) with its day and the project of the deal, which you also find with your other issues. The tab **Without a next step** shows whom you would forget.

**Private:** a customer is for the whole team or only for you. What everybody sees never points at something private.

**On a phone,** open your server in the browser. You find a customer, call with one tap, and write down what was said and what comes next.

## Mails

Put the address of your team into the blind copy of a mail, and the mail stands with the customer. [How that works](mail-in.md)

## Coming from 1.0

The first time 1.1 runs, the contacts of 1.0 become customers by themselves, once. People with the same company become one firm, however its name was written. Each firm, and each person without one, stands where the furthest of its people did, with its project, its assignee and its next issue: Won is furthest, then Offer, Talking and Lead. One person who buys is enough, and Lost needs all of them. Private contacts stay among themselves. Archived contacts stay archived, and get no stage.

A computer that still runs 1.0 goes on showing its contacts with their stages, and somebody can work there. When a stage changes there, the customer again stands where the furthest of its people does. If somebody moved the customer in 1.1 meanwhile, it only goes further from there, never back. Somebody who gets another company there counts for that firm from then on. A next issue that they choose is about the customer, and a contact that they add gets a stage and its firm. The other way round, 1.0 does not show where a customer was moved in 1.1, so update it soon. What 1.0 cannot do any more is turn a contact private or shared that belongs to a customer: 1.1 says which link is in the way.

## Bring in what you have

On the page **Customers**, choose **⋯ › Import**. Zack reads your HubSpot account with a key that you [keep in Zack](keys.md), or tables from any program as CSV or zip. You say which column is what.

You see first what is new, what changes and what stays out. Nothing that a person wrote in Zack is replaced, what somebody emptied stays empty, the same file twice adds nothing, and an import can be taken back as a whole. What a file does not say changes nothing. A line that fits two of your records changes neither, and of two lines with the same id the first one counts. The list says so. On the command line it is [`zack crm import`](use.md#bring-your-customers-over).

A team that comes from 1.0 has a deal for each customer already. The first deal that comes over for a customer takes its place, unless somebody worked with it.

A table that `zack export` wrote knows its records by their **Record ID**. Change it and bring it back, and exactly those records change. An import for the team touches nothing private, and a private one touches nothing of the team.

Two entries for one customer become one with **⋯ › Merge** on the customer. That can be undone, too.

## Agents

An agent may do the same. It fills in what is empty, and replaces what a person wrote only if a person told it to. Ask it for example:

- Who has not heard from us for two weeks?
- I just called Anna Berg. Write it down and remind me on Friday.
- Move Example GmbH to Offer.

Not heard from us means: no call that somebody took, no meeting and no mail of ours. For a firm, each of its people and each of its deals counts. What you wrote down about a firm stays with it when somebody leaves. What names only the person goes with them.

Whoever does not need customers turns them off for the whole team under [Settings](use.md#settings).
