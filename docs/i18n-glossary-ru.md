# Russian glossary

The words Zack uses in Russian, decided once. Read it before you translate a
single text, and add a term when you meet one that is not here. A text in
`packages/i18n/messages-ru` that disagrees with this page is a bug in the text.

The other two languages have their own page, [i18n-glossary.md](i18n-glossary.md).
How the files work is in [i18n.md](i18n.md), "Russian".

## How to translate

1. Print what is missing: `bun run i18n missing ru <file>`. It shows the
   English and the German text of every key.
2. Read both. The English says what is meant, the German often says it more
   exactly. When they differ, look at the place where the key is used
   (`grep -rn "webTasks.handBack" apps packages`).
3. Say the thing the way a Russian product would say it. Never translate word
   by word, never keep the English word order.
4. Write `packages/i18n/messages-ru/<file>.json`, plain `"key": "text"`.
5. `bun run i18n:generate && bun run i18n check`.

Leave a key out rather than guess: the reader sees English there.

## Voice

| | Russian | Not |
| --- | --- | --- |
| Address | «ты», always, small letter: *Проверь соединение.* | «вы», «Вы», «Пожалуйста, проверьте» |
| Text to the whole team ("What do you need?") | name the team: *Что нужно команде?*, *Что уже есть у команды* | *Что вам нужно?*, *у вас*, *вы знаете* |
| Buttons and menu items | infinitive: *Сохранить*, *Восстановить*, *Открыть снова* | *Сохрани*, *Сохранение* |
| Hints and errors to the reader | imperative with «ты»: *Выбери другое название.* | *Необходимо выбрать* |
| Something failed | «Не получилось» and what: *Не получилось отправить письмо.* | *Ошибка отправки*, *Не удалось осуществить* |
| Something happened (toast) | short, no person: *Одобрено*, *Восстановлено*, *Ответ дан* | *Вы одобрили*, *Задача была одобрена* |
| Something goes on | noun: *Загрузка…*, *Сохранение…* | *Загружается, подождите* |
| ё | wherever it belongs: *ещё*, *счёт*, *Лёгкая*, *её* | *еще*, *счет* |
| Dash | plain hyphen with spaces: *Причина - в журнале* | long dashes |
| Quotes | «так», inside them "so" | “so”, „so“ |
| Ellipsis | `…` right after the word: *Загрузка…*, *Передать…* | `...`, and the space before it that the source has |
| Capitals | first word only: *Рабочее пространство* | *Рабочее Пространство* |
| Numbers | 1 200 and 3,5, made by the code | numbers typed into a text |
| Dates | 31.12 and 27 декабря, 24-hour clock, made by the code | |

Short is part of the voice. A label must fit where the English one fits: a
tab, a column head and a button take one or two words. When the full word is
too long, choose another short word, never an abbreviation with a dot. The one
exception is «дн.» where the plural is not available (see below).

Product names stay in Latin letters: Zack, Slack, Telegram, Claude Code,
Codex, T3 Code, Google Meet, GitHub. They are not declined: *войти в Zack*,
*сообщения из Telegram*. Commands, keys, paths and names of settings stay as
they are.

## People: no gender

Zack does not know whether a person is a he or a she, and agents are neither.
A text must never have to guess, so past tense about a person, short
adjectives about the reader and «он/она» are out.

| Instead of | Write | Trick |
| --- | --- | --- |
| Мира создал(а) задачу | {name} создаёт задачу | present tense, for every line of a history |
| Мира назначил(а) Тони | {name} назначает исполнителя: Тони | the second name after a colon, so it is not declined |
| Ты назначен(а) | Эта задача теперь твоя | say what changed |
| Ты уверен(а)? | Удалить страницу? | ask about the action |
| Я не смог(ла) ответить | Не получилось ответить | no person |
| Я занят(а) | Сейчас я работаю в других темах | a verb in the present |
| Приглашён(а) Мирой | Приглашает {name} | turn it round, the name is the subject |
| от имени {owner} (on behalf of {owner}) | поручение: {owner} | the name after a colon. Without a name: *по поручению своего человека* |

A name is put in the nominative only. We cannot decline it. So a name is the
subject (*{name} ждёт твоего решения*), or stands after a colon or a dot
(*Исполнитель: {name}*, *Таймер идёт · {name}*). Never *от {name}*, *от
имени {name}*, *для {name}*, *с {name}*. A handle is an exception, it is read as
a sign: *Обратись к @{handle}* is fine. The same goes for project and client names, unless a
noun stands before them: *проект {name}*, *в проекте {name}*.

## Plurals

Russian has three forms, and the fourth is for fractions:

| Form | Numbers | Example |
| --- | --- | --- |
| `one` | 1, 21, 31, 101 | 21 задача |
| `few` | 2-4, 22-24 | 3 задачи |
| `many` | 0, 5-20, 25-30 | 11 задач |
| `other` | 1,5 | 1,5 задачи |

All four are needed. `one` is also 21, so it always shows the number. When one
alone needs words of its own, add `=1`. Verbs and adjectives change too, put
the whole phrase into every branch.

When the source has a number but no plural, do not write «задач(и)». Turn it
into a count: *Выбрано: {count}*, *Готово у агентов: {count}*.

## Terms

### Places

| English | Russian | Why |
| --- | --- | --- |
| Today | Сегодня | In a sentence with quotes: *в «Сегодня»*. |
| Inbox | Входящие | |
| Backlog | Бэклог | Settled word. *Отложенное* would be confused with snooze. |
| Pinboard | Свободные (tab), свободные задачи (sentence) | Tasks nobody has yet. *Доска* is already the board view, *Пинборд* says nothing. |
| Projects | Проекты | |
| All | Все; on its own Все задачи | |
| Team | Команда | |
| Knowledge / Wiki | Знания / Вики | *Вики* is not declined, feminine. |
| Saved (section of the wiki) | Сохранённое; one of them is *сохранённый чат* | A chat with an agent that somebody saved. The state after a save is *Сохранено*. |
| History | История | |
| Time | Время | |
| Ideas | Идеи | |
| Aces, Ace | Козыри, козырь | The card pun survives: what the team holds in its hand. *Тузы* sounds like important people, *Активы* like accounting. |
| Agents | Агенты | |
| People | Люди | A single one is *человек*, never *пользователь*. |
| Keys | Ключи | |
| Meetings | Встречи | |
| Chat | Чат | |
| Settings | Настройки | |
| Trash | Корзина | *в корзине*, *в корзину* |
| Archive | Архив | *убрать в архив*, *восстановить из архива* |
| Area (part of Zack) | Раздел | |
| Sidebar | Боковая панель | |

### Tasks

| English | Russian | Why |
| --- | --- | --- |
| Task | Задача | |
| Proposed | Предложено | A task that is not accepted yet. |
| Proposal | Предложение | |
| Draft | Черновик | Text that is not published yet. Not for a proposed task. |
| To do | К выполнению | |
| In progress | В работе | |
| Approval, Awaiting approval | Одобрение, Ждёт одобрения | *Согласование* is office language, *Проверка* sounds like a code review. |
| Approve / Reject | Одобрить / Отклонить | |
| Done | Готово | Also the button. *Выполнено* is longer and says no more. |
| Hand back, handed back | Вернуть, возвращено | The task goes back to who gave it. Not *Отказаться*: that sounds like a refusal of the person. These two words are only for this and for *вернуть в свободные*, never for Restore. |
| Handover (the act) | Передача, передать | Work goes from one to another. |
| Handover (the text), Summary | Сводка | How things stand, in a few lines. |
| Status (of a project) | Статус | |
| Blocker | Препятствие; *Заблокировано* as a state | *Блокер* is jargon. |
| Blocker cleared | Препятствие снято | |
| Question | Вопрос | |
| Assignee, Who | Исполнитель | *Кто* as a column head is too bare. |
| Assign / Unassign | Назначить / Снять исполнителя | |
| Unassigned | Без исполнителя | |
| Due, Due date | Срок | |
| Deadline | Крайний срок | |
| Schedule for a day | Запланировать на день | |
| Weight: Big / Hard / Easy | Вес: Крупная / Сложная / Лёгкая | Feminine, they stand for *задача*. |
| Priority: High / Medium / Low | Приоритет: Высокий / Средний / Низкий | |
| Side: Sales / Product | Направление: Продажи / Продукт | *Сторона* means nothing here. |
| Tag | Тег | Not *тэг*, not *метка*. |
| Link (between tasks) | Связь, связать | A web link is *ссылка*. |
| Comment | Комментарий | |
| Suggestion (a change) | Предложение; *предлагает правку* | |
| Subtask | Подзадача | |
| Epic | Эпик | |
| Custom field | Своё поле | |
| Choice (of a field) | Вариант | |
| Tick box | Флажок | |
| Routine | Регулярная задача | *Рутина* is boredom in Russian. |
| Reopen | Открыть снова | |
| Restore, restored | Восстановить, восстановлено | From the trash, the archive, an old version. Not *Вернуть*, that is Hand back. |
| Undo | Отменить | |
| Cancel (a dialog) | Отмена | |
| Cancel, Stop (a run) | Остановить | So it is never mixed up with *Отменить*. |
| I'll take it | Возьму | |
| Return to pinboard | Вернуть в свободные | |
| Keep 7 days / Discard | Оставить на 7 дней / Убрать | A task that would expire, a timer. |
| Discard, dismiss (a proposal, a suggestion, an idea) | Отклонить, отклонено | One word in tasks, Inbox, wiki, meetings, time and ideas. |
| Discard (own edits) | Отбросить | |
| Delete | Удалить | Only when it is gone for good. |
| Snooze | Отложить | |
| Pause | Button: Пауза; with a place to say more: На паузу; state: На паузе | |

### Projects, ideas, aces

| English | Russian | Why |
| --- | --- | --- |
| Company / Products / Consulting | Компания / Продукты / Консалтинг | |
| Subproject | Подпроект | |
| Milestone | Веха | |
| Roadmap | План | |
| Timeline (of a project) | Хронология | *История* is the page of all changes. |
| Focus | Фокус | |
| Next step | Следующий шаг | |
| Spark / Shortlist / Validation / Build | Искра / Отбор / Проверка / Разработка | The stages of an idea. |
| Parked (idea) | На паузе: *Идея на паузе* | *Отложить* is snooze. |
| Experiment | Эксперимент | |
| Pilot | Пробный запуск | |
| Assumption | Предположение | |
| Confidence | Уверенность | |
| Effort / Value | Усилия / Польза | *Ценность* is a big word for a score. A value of a field or a key is *значение*. |
| Metric | Показатель | |
| Threshold | Порог | |
| Evidence (for an idea) | Данные | It can speak against the idea, so not *Подтверждение*. Elsewhere it is *Доказательство*. |
| Feedback | Отзыв | |
| Dormant / Wake | Без движения / Возобновить | A project or an idea nobody touches. |
| Playbook | Сценарий | |
| Commitment / Opinion | Вклад / Мнение | Time, money or data against words. |
| Vote | Голос | |
| Lever | Рычаг | |
| Win | Успех | |
| Contact / Lead | Контакт / Лид | |
| Client | Клиент | |

### Time and money

| English | Russian | Why |
| --- | --- | --- |
| Time entry | Запись времени; after that *запись* | |
| Log time | Добавить время | |
| Timer | Таймер: запустить, остановить | |
| Weekly timesheet | Табель | |
| Timesheet (for the client) | Отчёт о работе | |
| Billing | Расчёты | |
| Invoice | Счёт | |
| Invoiced / Unbilled | Выставлено / Не выставлено | |
| Billable | Оплачиваемое | |
| Budget | Бюджет | |

### Inbox

| English | Russian | Why |
| --- | --- | --- |
| Stack / List | Стопка / Список | |
| Seen | Просмотрено | |
| Note (a notice) | Уведомление | |
| Notes (on an idea) | Заметки | |
| Accept (a draft, an idea) | Принять | |
| Apply (a change) | Применить | |
| Sign off (finished work) | Принять работу | *Одобрить* stays for approval. |
| Withdraw / Withdrawal | Отозвать / Отзыв запроса | *Отзыв* alone is feedback. |
| Evidence | Доказательство | For an idea it is *Данные*. |
| Noted | Записано | What agents did on their own, only to be seen. |
| Allow once / Decline | Разрешить один раз / Отклонить | |
| Morning digest | Утренняя сводка | |
| Notification (push) | Уведомление | |
| Quiet hours | Тихие часы | |

### Agents and machines

| English | Russian | Why |
| --- | --- | --- |
| Run | Запуск | |
| Runner | Раннер | |
| Limit per agent and day | *Новых страниц на агента в день* | A number stands beside it, so the genitive. |
| Session | Сессия | |
| Machine | Компьютер | *Машина* is a car first. A server is *сервер*. |
| Terminal | Терминал | |
| Folder | Папка | |
| Log | Журнал | |
| Token | Токен | |
| Key / Collection, Bundle | Ключ / Набор | |
| Credentials | Данные для входа | |
| Access, Permission | Доступ, разрешение | |
| Memory | Память | |
| Keep (what an agent noted), Pin / Unpin | Закрепить / Открепить | |
| Analyse / Analysis (of a source) | Разобрать / Разбор | |
| Sort, file (a saved chat, a source into the wiki) | Разобрать: *Разбирается*, *Разобрано* | The same word as Analyse: the text is read and its facts go where they belong. |
| Source | Источник | |
| Transcript, Dictate | Расшифровка, диктовать | |
| Voice memo | Голосовая заметка | |
| Prompt | Промпт | |
| Model | Модель | |
| AI | ИИ | |
| Provider / AI provider | Провайдер / ИИ-провайдер | Not *Поставщик ИИ*. |
| Request | Запрос | |
| Chores (checks in the background) | Фоновые задачи | |
| Capability | Возможность | |
| Skill | Навык | |
| Harness | The product's name (Claude Code, Codex), else *программа агента* | |
| Client (a program that connects, OAuth) | Программа | *Клиент* is a customer. |
| Collaborate | Совместно | The name of the access, everywhere. In a sentence that does not quote it: *совместная работа*. |

### People and access

| English | Russian | Why |
| --- | --- | --- |
| Account | Аккаунт | |
| Handle | Ник | `@toni`. *Имя пользователя* is a login. |
| Workspace | Рабочее пространство; *пространство* where it is short of room | |
| Owner | Владелец | Also *владелец встречи*, *владелец набора*. |
| Admin / Member / Guest | Администратор / Участник / Гость | |
| Group | Группа | |
| Invitation | Приглашение | |
| Sign in / Sign out | Войти / Выйти | |
| Email | Почта; *адрес почты* | *E-mail* and *имейл* are out. |
| Keyboard shortcuts | Горячие клавиши | |

### Pages and text

| English | Russian |
| --- | --- |
| Page | Страница |
| Publish / Unpublished | Опубликовать / Не опубликовано |
| Conflict | Конфликт: *разрешить конфликт* |
| Addendum | Дополнение |
| Title | Название (a page, a task); *заголовок* only inside a text |
| Description | Описание |
| Details | Подробности |
| Characters (length) | Знаки |
| Bullet points | Пункты |
| Retry, Try again | Button: Повторить. Sentence: Попробуй ещё раз. |
| Reload | Обновить |
| Close | Закрыть |
| Show more | Показать ещё |

## Examples

The catalogue has all of these or something close to them.

| English | Russian | Watch |
| --- | --- | --- |
| Upload failed. Check your connection and try again. | Не получилось загрузить. Проверь соединение и попробуй ещё раз. | what is wrong, then what to do |
| Only whoever has the task can hand it back. | Вернуть задачу может только её исполнитель. | meaning, not «тот, кто имеет» |
| That has just changed. Reload and try again. | Здесь только что были изменения. Обнови страницу и попробуй ещё раз. | |
| Hard tasks are done by a person. Assign it to someone. | Сложную задачу делает человек. Назначь её кому-нибудь. | one task, so singular in both sentences |
| You are not allowed to do that here. | У тебя нет на это прав. | short, no blame |
| I'll take it | Возьму | one word |
| Saving … | Сохранение… | noun, no space before the dots |
| Task claimed | Задача теперь твоя | not «Задача взята» |
| {name} is waiting for your decision | {name} ждёт твоего решения | the name is the subject |
| Assigned to @{handle} | Назначено: @{handle} | nothing to decline |
| *Mira* created the task | *Мира* создаёт задачу | present tense |
| *Mira* handed back | *Мира* возвращает задачу | add the object, or the line is unclear |
| on behalf of {owner} | поручение: {owner} | the genitive is not possible, so a colon |
| Restored | Восстановлено | |
| What do you need? | Что нужно команде? | the text is for the whole team |
| {inviter} invites you to Zack | {inviter} приглашает тебя в Zack | |
| Time for {client} has changed. | Клиент {client}: время изменилось. | a noun before the name, so nothing is declined |
| {count, plural, one {# task} other {# tasks}} | {count, plural, one {# задача} few {# задачи} many {# задач} other {# задачи}} | all four forms |
| {count, plural, one {# task is waiting} other {# tasks are waiting}} | {count, plural, one {# задача ждёт} few {# задачи ждут} many {# задач ждут} other {# задачи ждут}} | the verb changes too |
| {count, plural, one {One new note} other {# new notes}} | {count, plural, =1 {Новая заметка} one {# новая заметка} few {# новые заметки} many {# новых заметок} other {# новой заметки}} | `=1` for one alone, `one` keeps `#` for 21 |
| in {count, plural, one {# day} other {# days}} | через {count, plural, one {# день} few {# дня} many {# дней} other {# дня}} | after «через» the same forms as in the nominative, but *неделю*, *минуту* |
| {count} selected | Выбрано: {count} | no plural in the source, so a count |
| “{title}” was not saved: {reason} | «{title}» не сохранено: {reason} | |

## Names that decide the behaviour

Some texts are not only read. Leave their form alone:

- Keys ending in `words…` in `settingsWindow` are search words for the settings
  window: a list with commas, lower case. Write what a Russian reader would
  type, English words included, not a translation of the list.
- `messages-ru/dates.json` is done. Its short forms are used by the code that reads and
  writes dates, so a change there needs `packages/core/test/russian.test.ts`.
- `login.emailPlaceholder` is an example address and stays Latin.
