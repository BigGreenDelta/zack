# Track your time

Press <kbd>T</kbd> on an issue to start the timer, and again to stop it. You have one timer, the same on every device. It is at the bottom of the sidebar.

<p>
<picture>
  <source media="(max-width: 600px) and (prefers-color-scheme: dark)" srcset="media/time-phone-dark.webp">
  <source media="(max-width: 600px)" srcset="media/time-phone-light.webp">
  <source media="(prefers-color-scheme: dark)" srcset="media/time-dark.webp">
  <img src="media/time-light.webp" alt="The week in Zack. Each row is an issue or a project with its hours for each day, and below them the total, what of it is billable, and the hours of the agents apart." width="100%">
</picture>
</p>

**Forgot to start?** Under **Time**, type a phrase at the top: `1:30 yesterday Z-12 call with the customer`. A phrase without a time starts the timer. In your week, you can also press a cell and type how long.

**Forgot to stop?** If a timer runs for more than ten hours, or while the computer slept, Zack asks once when it should have stopped.

**Agents:** Zack notes how long an agent works on an issue and shows it apart. It counts as your time only if you say so.

**Who sees it:** you and the admins. Admins also see the week of the **Team**. On a project, under **Rate and budget**, they set whether its hours are billable, at which rate, and up to how many. The export writes a CSV file.

In a shell:

```sh
zack time start Z-12
zack time stop
zack time add 1:30 yesterday Z-12 call
```

## From Clockify

Export the detailed report there as CSV. Then choose **Import a CSV file** in the export menu under **Time**. You see what is new before anything is written, and the same file twice adds nothing.

To fetch everything with an API key instead:

```sh
zack keys set clockify/API_KEY --host api.clockify.me --as header:X-Api-Key
zack time clockify --key clockify/API_KEY
```

This writes a file that you import the same way.

Whoever does not need this turns **Time** off for the whole team under [Settings](use.md#settings).

[The rules in detail](TIME.md)
