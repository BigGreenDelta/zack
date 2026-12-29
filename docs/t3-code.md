# T3 Code

Every thread in [T3 Code](https://github.com/pingdotgg/t3code) can use Zack, whichever agent runs in it. An answer in Zack reaches the thread that asked as its next message.

When you connect a computer, the page where you approve asks whether T3 Code gets Zack. If T3 Code knows several accounts, it asks for each. Where you clear a box, Zack stays out until you tick it again.

| | |
| --- | --- |
| `zack connect --t3` | Put Zack into T3 Code without the page |
| `zack connect --no-t3` | Take it out |
| `zack connect --switch` | Ask again |

## Keep an older thread

While T3 Code runs, go to the folder of the project and run this with the name of your project in Zack:

```sh
zack keep --project website
```

Choose a thread, then each message by its number. You see the whole page before anything leaves the computer. After your yes it waits in Zack as a suggested page, word for word, with a link to the thread. What looks like a secret stays out. Only you and your agents see the page until you share it.
