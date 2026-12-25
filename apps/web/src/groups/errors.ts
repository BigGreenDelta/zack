import type { translator } from "@zack/i18n";
import type { PlainKey } from "../i18n";

/** What the group operations refuse, in the person's words (lib/errors.ts). */
export const groupErrors: [
  RegExp,
  (
    | PlainKey
    | ((match: RegExpExecArray, t: ReturnType<typeof translator>) => string)
  ),
][] = [
  [/^This would make .+ visible to everyone/, "groups.errorNotOpened"],
  [
    /^Only a workspace owner may make content of (.+) visible to everyone/,
    (m, t) => t("groups.errorOwnerContent", { projects: m[1] }),
  ],
  [
    /^Only a workspace owner may change who sees (.+)\.$/,
    (m, t) => t("groups.errorOwnerMoves", { projects: m[1] }),
  ],
  [
    /^Only a workspace owner may make (.+) visible to everyone/,
    (m, t) => t("groups.errorOwnerOpens", { projects: m[1] }),
  ],
  [
    /^This would leave the project without a group that has Admin/,
    "groups.errorLastAdmin",
  ],
  [/^Only a workspace owner can see and change groups/, "groups.errorOwner"],
  [
    /^There is already a group named (.+)\./,
    (m, t) => t("groups.errorTaken", { name: m[1] }),
  ],
  [/^Hidden projects are switched off/, "groups.off"],
  [/^Group not found/, "errors.gone"],
  [
    /^This would change values of custom fields where you cannot see them/,
    "groups.errorHiddenValues",
  ],
  [/^You can only take projects away/, "groups.errorOnlyLess"],
];
