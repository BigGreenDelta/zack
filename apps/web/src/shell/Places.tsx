import { useQuery } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { useState } from "react";
import { useLanguage, useT } from "../i18n";
import { buildLabel } from "../lib/build-info";
import {
  desktopDownloadLabel,
  getDesktopRelease,
  useDesktopPlatform,
} from "../lib/desktop-release";
import { useSignOut } from "../lib/sign-out";
import { openSettings } from "../settings/SettingsDialog";
import { copyVersion } from "../settings/VersionLine";
import { openViewPanel } from "../settings/view-panel";
import { Avatar } from "../ui/Avatar";
import {
  IconCopy,
  IconDownload,
  IconKeyboard,
  IconLogout,
  IconSettings,
  IconView,
} from "../ui/icons";
import { Menu, type MenuEntry } from "../ui/Menu";
import { usePlaceVisible } from "./areas";
import { useMe } from "./data";
import { navId, navPlaces } from "./nav";
import { useShell } from "./shell-state";
import { useNavTarget } from "./start";
import { barButton } from "./TopBar";

/**
 * Your face at the end of the bar, and behind it everything that is not one
 * of the four places: the other places (only those switched on), how it looks,
 * settings, shortcuts, the app for this computer and signing out.
 */
export function Places() {
  const t = useT();
  const me = useMe();
  const language = useLanguage();
  const visible = usePlaceVisible();
  const navigate = useNavigate();
  const target = useNavTarget();
  const signOut = useSignOut();
  const { setHelpOpen } = useShell();
  const [open, setOpen] = useState(false);
  const platform = useDesktopPlatform();
  const { data: release } = useQuery({
    queryKey: ["desktop-release"],
    queryFn: () => getDesktopRelease(),
    enabled: open && platform !== null,
  });
  const version = platform ? release?.platforms[platform]?.version : undefined;
  const places = navPlaces
    .filter((item) => visible(item.to))
    .map(
      (item): MenuEntry => ({
        id: navId(item),
        label: t(item.label),
        icon: <item.icon size={15} />,
        shortcut: item.shortcut,
        onSelect: () => void navigate(target(item)),
      }),
    );
  return (
    <Menu
      align="end"
      label={t("shell.account")}
      onOpenChange={setOpen}
      trigger={
        <button type="button" title={me.name} className={barButton} data-places>
          <Avatar actor={me} me size="md" />
        </button>
      }
      items={[
        ...places,
        "separator",
        {
          id: "view",
          label: t("view.title"),
          icon: <IconView />,
          shortcut: "view",
          onSelect: openViewPanel,
        },
        {
          label: t("shell.settings"),
          icon: <IconSettings />,
          onSelect: openSettings,
        },
        {
          label: t("shell.shortcuts"),
          icon: <IconKeyboard />,
          shortcut: "help",
          onSelect: () => setHelpOpen(true),
        },
        {
          id: "desktop-download",
          label: desktopDownloadLabel(version, language),
          icon: <IconDownload />,
          onSelect: () => void navigate({ to: "/desktop-app" }),
        },
        "separator",
        {
          label: `Zack ${buildLabel}`,
          icon: <IconCopy />,
          onSelect: () => void copyVersion(t),
        },
        {
          label: t("shell.signOut"),
          icon: <IconLogout />,
          onSelect: signOut,
        },
      ]}
    />
  );
}
