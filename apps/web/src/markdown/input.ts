import { type AnyExtension, InputRule } from "@tiptap/core";

// Wait for the word boundary after __bold__. A following letter or file
// extension, as in __init__.py, must leave the underscores in the editor.
function guard(rule: InputRule) {
  const delayed = rule.find instanceof RegExp && rule.find.test("__word__");
  return new InputRule({
    ...rule,
    find: delayed ? /(?:^|\s)__([^_]+)__[ \t]$/ : rule.find,
    handler(props) {
      const inner = props.match.at(-1);
      if (!inner || inner.trim() !== inner) return null;
      // Keep the space outside the range removed by the mark rule.
      if (delayed) props.range.to--;
      return rule.handler(props);
    },
  });
}

export function commentInput(extension: AnyExtension): AnyExtension {
  if (extension.name === "starterKit")
    return extension.extend({
      addExtensions() {
        return (this.parent?.() ?? []).map(commentInput);
      },
    });
  // The page rule selects the new image, so the next key would delete it.
  if (extension.name === "image")
    return extension.extend({ addInputRules: () => [] });
  if (
    !["bold", "italic", "code", "strike", "highlight"].includes(extension.name)
  )
    return extension;
  return extension.extend({
    addInputRules() {
      return (this.parent?.() ?? []).map(guard);
    },
  });
}
