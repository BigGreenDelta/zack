# Customers

Contacts, companies and deals, with everything that was said and what comes next. It works without a network like the rest of Zack.

**Add somebody.** Under **Contacts**, press <kbd>N</kbd> and type one line: `Anna Berg, anna@example.com, Example GmbH`. The company comes from the line or from the mail address. If the person is there already, Zack says so before you save.

**Write down what happened.** On the page of a contact, a company or a deal, choose note, call, mail or meeting. For a call, pick how it went and type what comes next, such as `Send the offer on Friday`. That line becomes a task with its day.

**See who is next.** **Tasks** shows what is overdue, for today and for later, by day, by customer or by month. **Work through** takes one after the other, with the customer beside it. In the lists, **No next step** finds everybody who would be forgotten.

**Move deals.** Drag a card to its next stage, or press <kbd>Alt</kbd> and an arrow key. A team starts with Lead, Talking, Offer, Won and Lost, and an admin renames, adds and removes stages. Amounts in two currencies are never added up.

**Make a list your own.** Filter, sort, choose columns, and save it as a view for yourself or for everybody. An admin adds fields of your own under **Settings › Customers**.

**On a phone,** open your server in the browser: search, call or mail with one tap, write down what was said, finish a task.

**Private:** a contact, a company or a deal is for the whole team or only for you. What everybody sees never points at something private.

## Coming from 1.0

The first time 1.1 runs, the contacts of 1.0 become customers by themselves, once. People with the same company become one firm, however its name was written. Each firm, and each person without one, stands in the stage that the furthest of its people had, with its project, its assignee and its next issue. Private contacts stay among themselves. Archived contacts stay archived, and get no stage.

A computer that still runs 1.0 goes on showing its contacts with their stages, and somebody can work there. A stage that they change moves the customer, unless somebody else from the firm is further. One person who buys is enough for won, and lost needs all of them. A next issue that they choose is about the customer from then on, and a contact that they add gets a stage and its firm. The other way round, 1.0 does not show where a customer was moved in 1.1, so update it soon. What 1.0 cannot do any more is turn a contact private or shared that belongs to a customer: 1.1 says which link is in the way.

## Bring in what you have

Under **Contacts**, choose **Import from HubSpot**. Either Zack reads the account with a key that you [keep in Zack](keys.md), or you drop the files of an export: contacts, companies, deals, notes and tasks, as CSV or as a zip, in English or German. Files of other programs work as well, and you say which column is what. Lead status and lifecycle stage stay out, because the stage of a customer is its deal. If you want them, name a field of your own for them.

You see first what is new, what changes and what stays out. Nothing that a person wrote in Zack is replaced, what somebody emptied stays empty, the same file twice adds nothing, and an import can be taken back as a whole. A line that fits two of your records changes neither, and the list says so.

A table that `zack export` wrote knows its records by their **Record ID**. Change it and bring it back, and exactly those records change. An import for the team touches nothing private, and a private one touches nothing of the team.

Two entries for one person become one with **Merge**. That can be undone, too.

## Agents

Agents read and write customers through the same operations as everybody. An agent fills in what is empty. What a person wrote, it replaces only if a person told it to. A contact that an agent creates belongs to the person behind it.

```sh
zack contact list
zack crm import companies.csv contacts.csv deals.csv
```

[Mails that land on their people](mail-in.md) · [The operations in detail](API_CONTRACT.md)

Whoever does not need this turns **Contacts** off for the whole team under [Settings](use.md#settings).
