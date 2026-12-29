# Keys

An agent asks for a key by its name, for a limited time. You release it in the browser. The value never goes through a chat.

## Give agents a key

1. Open **Keys** in the browser, at `/keys` on your server, and make a collection, which is a group of keys. Tick who may ask for its keys and who may release them. At first only you may release them.
2. Add the key there. If it is for a web API, open **Where may it be used** and enter the one host it is for, like `api.stripe.com`.
3. Tell the agent the name. It asks for the key, for 15 minutes, 30 minutes, 1, 8 or 24 hours, on one computer. You see that time and approve or reject.

**With a host,** the agent does not get the value, unless it asks to see it and you approve that. It tells Zack what to call:

```sh
zack keys call payments/STRIPE_KEY POST /v1/refunds -d charge=ch_1
```

Zack adds the key and makes the call from the server, only over HTTPS and only to that host. The agent gets the answer without the key in it. It can still do at that host whatever the key allows, until its time is over.

**Without a host,** for a command that needs the value itself, like a deploy tool:

```sh
zack keys run mail/MAIL_API_KEY -- ./send
```

The command gets the real value in its environment, and Zack removes it from what the command prints. The command can still misuse it or send it somewhere. Store keys that can do only what the agent needs.

## Two people have to say yes

For keys that could do the most harm, tick **Two people must say yes** on the collection. At least two people have to be able to release its keys. The card shows who said yes. The second person has an hour. One no ends it. Turning the rule off also takes two people, unless only one is left.

## On your second computer

If one of your agents holds a key on one computer, you can let it use the same key on another computer of yours. Press that computer on the card or at `/keys/use`. It ends there at the same time. A key that needs two yeses stays where it is.

## Your SSH key

At `/ssh-key` on your server, paste your public Ed25519 key. You see its fingerprint, and an admin other than you compares it with you and confirms it. Your colleagues then find the right key to let you in on a computer. It opens nothing by itself.

## Stop

Press **End** beside the key under [Access](access.md). Zack then hands it out no more. If a command may have kept the value, replace the key where it came from.
