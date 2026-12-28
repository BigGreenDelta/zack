"""Prints the copyright lines and notice files that cargo-about leaves out.

  cargo metadata ... | python3 notices.py <what cargo-about wrote>

cargo-about falls back to the bare text of a licence, without a name in it, when it does not
recognize the file of a crate, or when the file lies at the top of a git repository.
"""
import json, pathlib, re, sys

text = pathlib.Path(sys.argv[1]).read_text()
used = set(re.findall(r"^  (\S+) (\d\S*)", text, re.M))
bare = set()  # crates below a text whose copyright line is still a form to fill in
for part in text.split("=" * 80):
    head, _, body = part.partition("-" * 80)
    if re.search(r"Copyright \(c\) <year>", body):
        bare |= set(re.findall(r"^  (\S+) (\d\S*)", head, re.M))

lines, files, missing = {}, {}, []


def folder_of(package):
    return pathlib.Path(package["manifest_path"]).parent


for package in json.load(sys.stdin)["packages"]:
    crate = (package["name"], package["version"])
    if crate not in used:
        continue
    folder = folder_of(package)
    folders = [folder]
    if (package["source"] or "").startswith("git+"):  # up to the top of the checkout
        while not (folder / ".git").exists() and folder != folder.parent and not (folder / ".cargo-ok").exists():
            folder = folder.parent
            folders.append(folder)
    found = False
    for file in sorted(f for d in folders for f in d.iterdir() if f.is_file()):
        if re.match(r"(notice|third.?party)", file.name, re.I):
            files.setdefault(file.read_text(errors="replace").strip(), []).append(" ".join(crate))
        elif re.match(r"(licen[cs]e|copying|copyright)", file.name, re.I):
            for line in re.findall(r"^.*\bCopyright\b.*\d{4}.*$|^\s*Copyright \([cC©]\).*$", file.read_text(errors="replace"), re.M):
                line = " ".join(line.strip(" \t#*/").split())
                if "yyyy" in line or "<year>" in line:
                    continue
                found = True
                if crate in bare:
                    lines.setdefault(line, []).append(" ".join(crate))
    if crate in bare and not found:
        # Some name the holder only in the README, or as the authors of the crate.
        readme = "".join(f.read_text(errors="replace") for f in folder_of(package).glob("README*"))
        named = re.findall(r"^Copyright (?:\([cC]\)|©).*$", readme, re.M)
        named = named or ["Authors: " + ", ".join(package["authors"])] * bool(package["authors"])
        for line in named:
            lines.setdefault(line, []).append(" ".join(crate))
        if not named:
            missing.append(" ".join(crate))

rule = "=" * 80
print(f"\n{rule}\nCopyright lines of the crates whose licence text above has none")
for line, crates in sorted(lines.items()):
    print(f"\n{line}\n  " + ", ".join(sorted(set(crates))))
if missing:
    sys.exit("No holder found for " + ", ".join(sorted(missing)) + ". Look at the crate and name it here.")
for body, crates in files.items():
    print(f"\n{rule}\nNotices of {', '.join(sorted(set(crates)))}\n{'-' * 80}\n{body}")
