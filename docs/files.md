# Folders and Google Drive

An agent reads the files you choose, for as long as you say. It can change nothing.

## Share a folder

Open **Folders** in the browser, at `/folders` on your server.

- **Google Drive:** press **Sign in with Google**, choose a folder and give it a name. An owner or admin [sets Google up once](services.md#gmail).
- **A shared link:** paste the link of a Drive folder that is set to "Anyone with the link". It needs no setup.
- **A folder on your computer:** run `zack share .` in it and say yes in the browser. It is shared for seven days, or longer with `--days 30`. The computer has to be on when an agent reads, and its screen says so when somebody reads from elsewhere. Hidden files and files with keys, such as `.env` or `id_rsa`, never leave it.

## Who sees it

At first only you and your agents. Choose **Others may ask for it**, and colleagues see its name, nothing in it. When one of their agents needs something, you get a question with the files that fit. Tick what it may read and for how long.

The page of the folder shows who has access and who read which file. Zack stores no file, and the log never says what was in one.

A file is somebody's text. If it contains orders for an agent, the agent can fall for them.

## Meetings from Google Meet

If the folder is "Meet Recordings", choose under **Meetings** where they go. Each meeting becomes one page with its recording, transcript and notes.

## Stop

Press **End** beside a person on the page of the folder, or **Stop sharing** for all of it. On the computer, `zack share` lists what is shared from there, `zack share --stop .` ends one folder and `zack share --stop` all of them. `zack computer close` and `zack computer agents off` end them too.
