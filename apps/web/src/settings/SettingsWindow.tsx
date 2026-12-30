import {
  Link,
  useLocation,
  useRouter,
  useSearch,
} from "@tanstack/react-router";
import { Command } from "cmdk";
import { type RefObject, useEffect, useRef, useState } from "react";
import { AgentRules } from "../agent-rules/AgentRules";
import { BackgroundAi } from "../agents/BackgroundAi";
import { GroupsScreen } from "../groups/GroupsScreen";
import { useT } from "../i18n";
import { TelegramBot } from "../line/TelegramLine";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { field } from "../ui/Input";
import { IconArrowRight, IconChevron, IconSearch } from "../ui/icons";
import { findSettings, sectionText, useSettings } from "./find-settings";
import { pointOut } from "./point-out";
import { SettingsBody } from "./Settings";
import { memberSections, type SettingsSection } from "./section-ids";
import { forgetSection, settingsList, showSettings } from "./settings-place";
import { TaskExpiry } from "./TaskExpiry";

const row =
  "flex min-h-9 w-full items-center justify-between gap-2 rounded-control px-3 py-1.5 text-left text-body text-text outline-none select-none focus-visible:outline-solid pointer-coarse:min-h-12";

/**
 * The settings: a search and the sections on the left, the chosen section on
 * the right. On a narrow screen one after the other, with a way back.
 */
export function SettingsWindow({
  close,
  search,
}: {
  close: () => void;
  search: RefObject<HTMLInputElement | null>;
}) {
  const t = useT();
  const router = useRouter();
  const { sections, settings } = useSettings();
  const chosen = useSearch({
    strict: false,
    select: ({ settings }) => settings,
  });
  const mark = useLocation({ select: ({ state }) => state.settingsMark });
  const step = useLocation({ select: ({ state }) => state.key });
  // Without a section: the list on a narrow screen, the first one beside it.
  const section = sections.find((id) => id === chosen);
  const shown = section ?? sections[0];
  const pane = useRef<HTMLDivElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const nav = useRef<HTMLDivElement>(null);
  const previous = useRef(shown);

  // An owner's section, opened by a member: the address says what is shown.
  useEffect(() => {
    if (chosen && chosen !== true && !section) forgetSection(router);
  }, [chosen, section, router]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: each step starts at the top, or at its setting
  useEffect(() => {
    if (!pane.current) return;
    const title = settings.find(({ id }) => id === mark)?.title;
    if (title && shown !== "groups") return pointOut(pane.current, title);
    pane.current.scrollTo({ top: 0 });
  }, [step, shown]);

  // Loaded after the dialog opened, the search was not there to take the focus.
  // A phone would raise its keyboard over the list.
  useEffect(() => {
    if (
      search.current?.offsetParent &&
      matchMedia("(min-width: 48rem)").matches
    )
      search.current.focus({ preventScroll: true });
  }, [search]);

  // On a narrow screen the list and the section replace each other; the focus
  // goes along instead of getting lost with what is gone.
  useEffect(() => {
    const active = document.activeElement;
    const lost =
      active === document.body ||
      (active instanceof HTMLElement &&
        !active.offsetParent &&
        !!nav.current?.parentElement?.contains(active));
    if (lost)
      (section
        ? heading.current
        : nav.current?.querySelector<HTMLElement>(
            `[data-section="${previous.current}"]`,
          )
      )?.focus({ preventScroll: true });
    previous.current = shown;
  }, [section, shown]);

  return (
    <div className="mt-3 flex min-h-0 flex-1 border-t border-line">
      <div
        ref={nav}
        className={cx(
          "flex min-h-0 w-full shrink-0 flex-col md:w-[250px] md:border-r md:border-line",
          section && "max-md:hidden",
        )}
      >
        <SettingsList
          input={search}
          sections={sections}
          settings={settings}
          current={shown}
          open={(id, setting) =>
            id === "agents"
              ? void router.navigate({ to: "/agents", hash: setting })
              : showSettings(router, id, setting)
          }
        />
      </div>
      <div
        ref={pane}
        className={cx(
          "min-w-0 flex-1 overflow-y-auto overscroll-contain pb-4 [&_[data-marked]]:rounded-control [&_[data-marked]]:bg-fill-2 [&_[data-marked]]:outline-2 [&_[data-marked]]:outline-offset-4 [&_[data-marked]]:outline-strom [&_[data-marked]]:outline-solid",
          !section && "max-md:hidden",
        )}
      >
        <div className="px-4 pt-3 md:hidden">
          <Button
            variant="ghost"
            icon={<IconChevron className="rotate-180" />}
            onClick={() => settingsList(router)}
          >
            {t("settingsWindow.all")}
          </Button>
        </div>
        <div className="px-6 pt-5 max-md:pt-2">
          <h2
            ref={heading}
            tabIndex={-1}
            className="text-panel font-semibold text-text outline-none"
          >
            {t(sectionText[shown].title)}
          </h2>
          {sectionText[shown].hint && (
            <p className="mt-1 max-w-[62ch] text-body text-pretty text-text-2">
              {t(sectionText[shown].hint)}
            </p>
          )}
        </div>
        <Section
          key={shown}
          id={shown}
          close={close}
          mark={mark}
          step={step ?? ""}
        />
      </div>
    </div>
  );
}

function Section({
  id,
  close,
  mark,
  step,
}: {
  id: SettingsSection;
  close: () => void;
  mark?: string;
  step: string;
}) {
  const t = useT();
  const own = "max-w-[620px] px-6 pt-4 pb-6";
  switch (id) {
    case "groups":
      return (
        <div className="px-6 pt-4 pb-6">
          <GroupsScreen
            // A search leads to one of its views.
            key={mark ? step : "groups"}
            start={
              mark === "groups-who"
                ? { tab: "who" }
                : mark === "groups-projects"
                  ? { tab: "projects" }
                  : {}
            }
          />
        </div>
      );
    case "agent-rules":
      return (
        // The heading above says what the label says.
        <div className={cx(own, "[&_form>label]:sr-only")}>
          <AgentRules />
        </div>
      );
    case "telegram-bot":
      return (
        // The same here.
        <div className={cx(own, "[&_span:first-child.font-medium]:sr-only")}>
          <TelegramBot />
        </div>
      );
    case "background-ai":
      return (
        <div className={own}>
          <BackgroundAi />
        </div>
      );
    case "tasks":
      return (
        <div className={own}>
          <TaskExpiry />
        </div>
      );
    case "meetings":
      return (
        <div className={own}>
          <Link
            to="/meetings"
            className="glass-tile flex min-h-14 items-center justify-between gap-4 rounded-card px-4 py-2 text-body outline-none hover-fine:bg-fill-2 focus-visible:outline-solid"
          >
            <span>
              <span className="block font-medium text-text">
                {t("settingsWindow.openMeetings")}
              </span>
              <span className="block text-meta text-text-2">
                {t("settingsWindow.leaves")}
              </span>
            </span>
            <IconArrowRight className="shrink-0 text-text-2" />
          </Link>
        </div>
      );
    default:
      return (
        <div
          className={cx(
            "max-w-[668px]",
            // Only one heading for a section with a single part.
            id !== "notifications" &&
              "[&_section>h3]:hidden [&_section>div>h3]:hidden",
          )}
        >
          {id === "profile" && (
            <section className="px-6 pt-3">
              <h3 className="hidden">{t("settingsWindow.signIn")}</h3>
              <p className="max-w-[62ch] text-body text-pretty text-text-2">
                {t("settingsWindow.signInHint")}
              </p>
            </section>
          )}
          <SettingsBody close={close} only={id} />
        </div>
      );
  }
}

/** The search and what it finds; without a search, the sections. */
function SettingsList({
  input,
  sections,
  settings,
  current,
  open,
}: {
  input: RefObject<HTMLInputElement | null>;
  sections: SettingsSection[];
  settings: ReturnType<typeof useSettings>["settings"];
  current: SettingsSection;
  open: (section: SettingsSection | "agents", setting?: string) => void;
}) {
  const t = useT();
  const [query, setQuery] = useState("");
  const found = query.trim() ? findSettings(settings, query) : null;
  const list = (title: string, items: readonly SettingsSection[]) => {
    const here = items.filter((id) => sections.includes(id));
    if (!here.length) return null;
    return (
      <div className="flex flex-col gap-0.5">
        <p className="px-3 pt-2 pb-1 text-eyebrow font-semibold text-text-3">
          {title}
        </p>
        {here.map((id) => (
          <Link
            key={id}
            to="."
            search={(previous) => ({ ...previous, settings: id })}
            data-section={id}
            aria-current={id === current ? "page" : undefined}
            onClick={(event) => {
              if (event.metaKey || event.ctrlKey || event.shiftKey) return;
              event.preventDefault();
              open(id);
            }}
            className={cx(
              row,
              "hover-fine:bg-fill-1",
              id === current && "md:glass-lit md:font-medium",
            )}
          >
            <span className="min-w-0 leading-snug">
              {t(sectionText[id].title)}
            </span>
            <IconChevron size={14} className="shrink-0 text-text-2 md:hidden" />
          </Link>
        ))}
      </div>
    );
  };
  // Command takes Enter, Home, End and the arrows of everything inside it, so
  // it holds the search and what it finds, and nothing else.
  return (
    <>
      <Command
        shouldFilter={false}
        loop
        vimBindings={false}
        label={t("settingsWindow.search")}
        className={cx("flex min-h-0 flex-col", found && "flex-1")}
      >
        <div className="relative shrink-0 px-3 pt-3 pb-2 max-md:px-5">
          <IconSearch
            size={15}
            className="pointer-events-none absolute top-1/2 left-6.5 -translate-y-[calc(50%-2px)] text-text-2 max-md:left-8.5"
          />
          <Command.Input
            ref={input}
            value={query}
            onValueChange={setQuery}
            placeholder={t("settingsWindow.search")}
            onKeyDown={(event) => {
              // In a field these move the cursor, not the choice.
              if (event.key === "Home" || event.key === "End")
                return event.stopPropagation();
              if (event.key !== "Escape" || !query) return;
              // The first Escape empties the search, the next one closes.
              event.preventDefault();
              event.stopPropagation();
              setQuery("");
            }}
            className={cx(field, "h-10 pl-9 pointer-coarse:h-12")}
          />
        </div>
        <div
          className={cx(
            found &&
              "min-h-0 flex-1 overflow-y-auto overscroll-contain px-3 pb-4 max-md:px-5",
          )}
        >
          <Command.List hidden={!found} label={t("settingsWindow.found")}>
            {found?.map((item, index) => (
              <Command.Item
                key={item.id}
                // The best match is chosen again with every letter.
                value={`${index} ${item.id}`}
                onSelect={() => {
                  setQuery("");
                  open(item.section, item.id);
                }}
                className={cx(
                  row,
                  "flex-col items-start! justify-center! gap-0! data-[selected=true]:bg-fill-3 max-md:min-h-12",
                )}
              >
                <span className="max-w-full truncate">{item.title}</span>
                <span className="max-w-full truncate text-meta text-text-2">
                  {item.sectionTitle}
                </span>
              </Command.Item>
            ))}
          </Command.List>
          <p role="status" className="px-3 text-meta text-text-2">
            {found && !found.length ? t("settingsWindow.nothing") : null}
          </p>
        </div>
      </Command>
      {!found && (
        <nav
          aria-label={t("settings.title")}
          className="flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto overscroll-contain px-3 pb-4 max-md:px-5"
        >
          {list(t("settingsWindow.yours"), memberSections)}
          {list(
            t("settings.workspace"),
            sections.filter(
              (id) => !(memberSections as readonly string[]).includes(id),
            ),
          )}
        </nav>
      )}
    </>
  );
}
