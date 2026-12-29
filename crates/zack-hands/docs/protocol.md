# The protocol of zack-hands

Version 1. Two sides speak over any stream of bytes in both directions: the **session** on the machine being worked on
(`Session::serve`), and the **client** (`Client`). Who may open the stream is not decided here; it must be private and
authenticated. The program `zack-hands look|work [seconds]` runs one session over its stdin and stdout.

The protocol comes from `pi-env` (https://github.com/earendil-works/pi, `packages/env`). Differences: no sync line, a
level, an end with an answer, commands left in the background end with the session, no kept terminals, watching,
search, HTTP, output window or port forwards.

## Level and end

A session is created with a level and, if wanted, a time. Both are kept on the machine itself.

- `look` answers `hello`, `end`, `lstat`, `realpath`, `open`, `pread`, `fstat`, `opendir`, `readdir`, `listFiles` and
  `close`. Every other operation, known or not, fails with `EPERM`. It reads whatever this user can read.
- `work` answers everything below, with the rights of this user.

A session ends for one of four reasons: `asked` (`end`, or `Session::end` on the machine), `time`, `silent` (no byte
from the client for 30 seconds) and `gone` (the stream closed, or nobody reads what the session answers). Time and silence are measured by the monotonic and the
wall clock, whichever says more, so sleep counts: a machine that slept past the end stops within a second of waking.

From then on every request fails with `ended`. The session kills every command, what finished commands left in the
background, and every process of this user that still carries the session's mark in its environment
(`ZACK_HANDS_SESSION`; Linux and macOS), and waits up to five seconds for them and for file operations. Its last frame
is the event `{ kind: "ended", why, left }` with id 0. **`left: 0` means that all of it stopped**; another number counts
what did not, such as a program somebody started as root. A client that loses contact before that frame knows only
that the session ends by itself within 30 seconds.

What is not found: work given to another service (cron, systemd, launchd, the Windows task scheduler), a process that
left its session and cleared its environment, and on Windows the children of packaged apps, which leave every job. If
the process that runs the session is killed by force, Windows ends its commands with it; Linux and macOS do not.

## Frames

Every frame, in both directions:

```text
u32 length      bytes after this field
u8  type
u32 id          request id; 0 for frames that belong to no request
u32 jsonLength
json            UTF-8 JSON object, jsonLength bytes
bytes           raw payload, the remaining length - 9 - jsonLength bytes
```

All integers are big-endian. A frame is at most 16 MiB, the JSON of a request 1 MiB and the payload of an answer 4 MiB;
larger transfers are split by the client. A framing error ends the session.

| type | name | direction | meaning |
|---|---|---|---|
| 1 | request | client → session | `json.op` names the operation |
| 2 | result | session → client | success of request `id`; the request is finished |
| 3 | error | session → client | failure of request `id`; the request is finished |
| 4 | event | session → client | something on the way: output, a started program, the end |
| 5 | cancel | client → session | stop request `id`; `{ mode: "kill" }` kills without aborting |
| 6 | ping | both | every 5 seconds |

Errors are `{ code, message, syscall?, path? }`. `code` is a Node-style code (`ENOENT`, `EISDIR`, …) or one of
`spawn_error`, `timeout`, `aborted`, `ended`. Only codes are part of the contract.

A request's id is not 0 and none that is still running, or it fails with `EINVAL`.

Paths are absolute. Contents and output travel as raw payload. On Windows a path is one on a drive of the machine: shares
(`\\server\…`), pipes and other devices (`\\.\…`, `CON`) fail with `NOT_REGULAR`, at both levels.

A request is registered before it runs, so a cancel right behind it is not lost. `exec`, `pty` and `process` are killed
and finish with `aborted`; with `mode: "kill"` they finish with the killed program's status. `listFiles` stops between
entries. Other operations are short and finish normally.

Results, errors and pings go before queued output, so a slow link delays bulk data, not replies. Input for programs is
handled in the order it arrives.

## Limits

Whoever hits one hears which, and everything else goes on.

- 32 `exec`, `pty` and `process` requests run at once, one more fails with `EMFILE`. At most 4096 handles are open.
- 256 MiB of what the client sent may wait: staged writes, input that a program has not read, requests in line. More
  fails with `EAGAIN`.
- A command, or an answer with content, waits while more than 4 MiB are unsent, as with a full pipe. If 32 MiB of small
  answers are unsent, nobody reads them, and the session ends with `gone`.
- `readdir` stops after 1 MiB of names, with `done: false`.
- The Rust client stops a request once 64 MiB of its output wait for whoever asked, which then fails with `output_limit`.

## Operations

`hello { protocol }` → `{ protocol, level, secondsLeft, os, arch, home, separator, tmpdir, shell }`. `secondsLeft` is
`null` without an end; it is a duration, because two machines need not agree on the time. `os` and `arch` are Rust's
names. `shell` is `bash` or `powershell`.

`end` has no result: the event `ended` answers it.

| op | fields | result |
|---|---|---|
| `lstat` | `path` | `info` |
| `realpath` | `path` | `{ path }` |
| `write` | `path`, `append?`, `parents?` (default true), `keep?`, payload | `{}`; with `keep`, `{ handle }` for `writeChunk`. Without both, the file gets all of the content or keeps the old one |
| `writeChunk` | `handle`, payload | appends, in the order of arrival; after a failure later chunks fail with `EBADF` |
| `write` with `stage` | `path`, `size`, `parents?`, payload | `{ handle }` of a write of `size` bytes, held in memory: nothing on disk changes until `commit` |
| `stageChunk` | `handle`, `offset`, payload | in any order; `EINVAL` outside `size` or over an earlier chunk |
| `commit` | `handle` | writes it like `write`; `EINVAL` before touching the file if bytes are missing |
| `truncate` | `path`, `size` | |
| `fsync`, `fsyncdir` | `path` | |
| `rename` | `path`, `to` | |
| `mkdir` | `path`, `recursive` | |
| `rm` | `path`, `recursive`, `force` | as Node's `fs.rm` |
| `mkdtemp` | `path` (a prefix) | `{ path }` |
| `open` | `path`, `noFollow?` | `{ handle, info }`; regular files only, never waits |
| `pread` | `handle`, `offset`, `length` | payload, at most 4 MiB of it; empty at the end |
| `fstat` | `handle` | `info` |
| `opendir` | `path` | `{ handle }` |
| `readdir` | `handle`, `max` | `{ entries, done }`, entries `{ name, info }` or `{ name, error }` |
| `close` | `handle` | |

`info` is `{ name, kind, size, mtimeSec, mtimeNsec, dev, ino }`, `kind` one of `file`, `directory`, `symlink`, `other`.

A `write` as a whole and a `commit` put the content into a new file beside the old one, which then takes its place with
the same rights. A link stays, and the file behind it changes. Where a new file would lose something (another name of
the file, another owner, extended attributes) or cannot be made, the file itself is changed, after everything that needs
more room has been written.

`listFiles { path, hidden?, gitignore?, exclude?, maxEntries?, maxBytes?, timeoutMs? }` → `{ count, truncated }` lists
the tree below a folder without following links. The payload has one record per entry: `f`, `d` or `l`, the path relative to
`path` with `/`, and a NUL byte, depth first, siblings in byte order. `.git` and the names in `exclude` are left out, and
with `gitignore` (default true) what git ignores. It stops at 50 000 entries, 4 MiB or 10 seconds unless told otherwise.

`exec { command | argv, cwd, env?, inheritEnv?, timeoutMs? }` → `{ exitCode }` runs a line in the shell (`bash`, or `sh`
where there is none; PowerShell on Windows) or a program with its arguments. Events `{ kind: "output", stream }` carry
decoded text. Its stdin is empty.

`process { argv, cwd, env?, inheritEnv? }` → `{ exitCode }` runs a program with pipes: an event `{ kind: "started",
pid }`, then `{ kind: "output", stream }` with raw bytes. `processWrite { target }` writes the payload to its stdin,
`processCloseStdin { target }` closes it after what was queued; `target` is the id of the `process` request. When the
program exits, whatever it started is killed.

`pty { argv?, cwd, env?, inheritEnv?, cols, rows }` → `{ exitCode }` runs a program in a terminal (`openpty`; on Windows the
system's pseudo-console, version 1809 or later), without `argv` the user's login shell. Events as for `process`, without
`stream`. `ptyWrite { target }` types the payload, `ptyResize { target, cols, rows }` changes the size,
`ptyForeground { target }` says what is in front: `{ kind: "program" }`, `{ kind: "job", pid, name }` or, always on
Windows, `{ kind: "unknown" }`. When the program exits, what is left in its terminal is killed.
