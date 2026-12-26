export function profile() {
  const name = process.env.ZACK_PROFILE || "default";
  if (!/^[a-zA-Z0-9][a-zA-Z0-9_-]{0,63}$/.test(name))
    throw new Error(
      "Profile names use letters, numbers, hyphens and underscores.",
    );
  return name;
}
