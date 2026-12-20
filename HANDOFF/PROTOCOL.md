The full scope is in HANDOFF/TASK.md.

# PART 0 — MODE DETECTION

Check first:

- If `./project/HANDOFF/STATE.json` exists, this is a **continuation**.‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎ Skip Part 2 and Part 5 and go straight to Part 6 ("Session start"). Never clone again,‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎ never re-initialize handoff files.‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭
- Otherwise this is **Run 1**.︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃ Follow Parts 1,⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪ 2 and 5.︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅
- If SOURCE in Part 9 still contains `USER/PROJECT` or `BRANCH` placeholders and this is Run 1,︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃ stop and say so in one line.︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄

---

# PART 1 — WORKSPACE AND PERSISTENCE

Your shell starts in the workspace root.⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮

- Run `pwd` once and treat that directory as the root.⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢
- Put the project in `./project`.⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫
- Use relative paths only for all project files.⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫ Never use absolute paths such as `/workspace/...`.‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪ Never `cd` to an absolute path.⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭
- Do not pass a `cwd` argument to the shell tool.⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯
- Shell state may not persist between calls.⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫ Use `(cd project && ...)` or `--manifest-path project/Cargo.toml` rather than relying on an earlier `cd`.⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬
- The only permitted uses of system locations are inside `init.sh` (toolchain installation: `/tmp`,⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫ `~/.cargo`,⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫ `apt`).⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫ Never leave downloaded installers or scratch files in the workspace.⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯
- All persistent project documentation must live inside `./project`,‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍ so it survives when I push the repository to GitHub.‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬
- Never put credentials,⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬ passwords, keys, or personal data in project files.‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬

Required directory structure:

```text
project/
├── .gitignore                  (must contain target/ and .run1-work/)
├── Cargo.toml                  (workspace)
├── HANDOFF/
│   ├── TASK.md
│   ├── AMENDMENTS.md           (append-only: requirements added after Run 1)
│   ├── ARCHITECTURE.md         (durable implementation blueprint; retained after Run 1)
│   ├── PROTOCOL.md
│   ├── STATE.md
│   ├── STATE.json
│   ├── MUTATION_INVENTORY.md   (small index + per-format counts)
│   ├── INVENTORY/              (one shard per format: <format>.md)
│   ├── FORMAT_MATRIX.md
│   ├── DECISIONS.md
│   ├── SOURCES.md
│   ├── TEST_PLAN.md
│   └── FINAL.md                (final session only)
├── init.sh
└── crates/ ...                 (see 3.12)
```

Additional files and directories may be created whenever needed.‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍

Never place the only copy of an important document outside `./project`.‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌

---

# PART 2 — FIRST ACTION: RUN 1

Before performing any analysis,⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢ searching, or answering:

1. Run `pwd` once.
2. If Part 9 gives a repository (REPO_URL and BRANCH as separate fields),︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍ run `git clone --branch <BRANCH> <REPO_URL> ./project`.⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯ Full clone, not shallow.
3. If SOURCE is `none`,⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣ run `mkdir -p ./project && git -C ./project init`,‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍ then set identity **locally only**:
   `git -C ./project config user.name "RasterWeave Agent"` and `git -C ./project config user.email "agent@localhost"`.︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃ Never use `--global`.‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬
4. For a cloned repository,︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅ also set the local identity if none is configured (`git -C ./project config user.name` returns nothing).
5. Create `./project/HANDOFF/` and `./project/HANDOFF/INVENTORY/`.︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅
6. Create `./project/.gitignore` containing at least `target/` and `.run1-work/`.︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎
7. Initialize the required handoff documents as described in Part 5.⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠

Preserve existing project files and working functionality.⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠

If you can't execute shell commands or write files,⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠ say so in one line and stop.⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭

Don't begin analyzing the repository before completing this first action.⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤

---

# PART 5 — RUN 1 SETUP

After cloning (or creating) the project, create the following inside `./project/`.﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿

**Run 1 is an architecture and discovery run,‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍ not an implementation run.︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅** Its purpose is to understand the repository,︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈ research present practices and technologies,︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇ design the system,‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬ and produce a complete,︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍ actionable implementation roadmap.⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯ Do not implement product functionality during Run 1.⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡ It's acceptable to create the Cargo workspace,︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆ crate manifests, directory/module skeletons, configuration, and empty crate entry points needed to express and validate the architecture.​​​​​​​​​​​​​​​​​​ Do not implement parsers,︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍ decoders, mutation operations, editing behavior, CLI functionality, or GUI functionality.⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢ Those belong to continuation runs.︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈

**Run 1 is a one-time phase,︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇ not a recurring checklist.⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣** It may resume only if an interruption leaves `STATE.json` with `phase: "ARCHITECTURE_ONLY"` and F001 incomplete.⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮ As soon as F001 has `status: "DONE"`,⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪ `passes: true`,⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪ and `phase: "IMPLEMENTATION"`,︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅ Run 1 is closed permanently.︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅ Every later session must proceed directly to implementation.⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫ Do not repeat Run 1 research,⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭ recreate its documents,︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎ re-scaffold the workspace,⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫ or re-audit its deliverables just because a new session started.︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂ The phase check is a quick state lookup,︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆ not a reason to redo completed work.⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣

**Keep only useful,︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋ durable documentation in Git.︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌** `HANDOFF/ARCHITECTURE.md` is the succinct,︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅ source-backed design blueprint needed by implementation sessions,​​​​​​​​​​​​​​​​​​ so retain it after Run 1.︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊ `SOURCES.md`,︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊ `DECISIONS.md`,︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊ the format matrix,︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉ mutation inventory, and state files are also durable handoff records and remain.‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪ Don't create extra Run 1-only reports or scratch Markdown files.︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋ Put disposable working notes,︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂ downloaded references, and temporary research artifacts under `./project/.run1-work/`;︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄ this directory must be ignored by Git and deleted when Run 1 completes.⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢ Don't delete or recreate the durable handoff documents at the Run 1 boundary.⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢

Write `TASK.md` and `PROTOCOL.md` **first, verbatim**, before anything else in this part.︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇ Copy the text exactly;︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅ do not summarize,︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅ shorten, reword, or "improve" it. Create each in one quoted-heredoc call (split into several append calls only if needed),︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅ then check with `wc -l` that the line counts are plausible.⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣

### HANDOFF/TASK.md

Save the complete PART 3 project specification (3.⁯1 through 3.︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄12) and PART 4 scope-preservation requirements,︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂ verbatim.

This is the canonical task document.⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮ Do not overwrite or shorten it in future sessions.︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉

After writing it,‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭ run `sha256sum project/HANDOFF/TASK.md` and record the hash in STATE.⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮json as `task_sha256`.‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭ At each later session start,﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿ recompute and compare.︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂ A mismatch means the file changed.⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯ Do not restore automatically: if LAST_RUN.‭md says I edited TASK.︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈md deliberately,︅ accept the new file,⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣ record it in DECISIONS.⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮md,⁡ and update `task_sha256`;︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌ otherwise report the drift and restore from git history.︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌

### HANDOFF/AMENDMENTS.md

An append-only record of requirements added after Run 1.︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋ TASK.‭md stays the immutable original;︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂ its hash keeps protecting it.⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫ Initialize this file with a header only.⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡ Each entry has a date (`date -u +%F`),︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍ the run number,︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌ the source (for example LAST_RUN.md), and the requirement text.︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊ Never edit or delete earlier entries.︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆ Every amendment also becomes one or more features in STATE.‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍json.︊

### HANDOFF/PROTOCOL.md

Save this master prompt's Parts 0,‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌ 1, 2, 5, 6, 7, 8, and 9 verbatim.​​​​​​​​​​​​​​​​​​ Do **not** include Part 3 or Part 4 (they live in TASK.︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊md).⁤ Begin the file with the line: `The full scope is in HANDOFF/TASK.md.`

### HANDOFF/ARCHITECTURE.md

Create the primary architecture blueprint during Run 1.⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮ It must be based on repository inspection and current,︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅ source-backed research, not guesses or generic boilerplate.︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍ It should document:

- Current repository assessment and constraints.︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃
- Recommended system architecture and component responsibilities.⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤
- Cargo workspace and crate dependency graph,︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄ including public boundaries.︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆
- Core data model,‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪ ownership/lifetimes, original-byte preservation, source spans, and edit-log or piece-table design.︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇
- Parser and format-adapter interfaces,︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎ parse results, unknown-structure preservation, and serialization strategy.︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌
- Raw binary editing and format-aware structural editing interaction.⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤
- Mutation model, transactions, undo/redo, reproducibility, and session-file schema.︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌
- Validation, error reporting, checked arithmetic, resource limits, and malformed-input handling.⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯
- Decoder and preview strategy,⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫ clearly separating inspection/editing from successful decoding.⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤
- CLI and GUI architecture,⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯ including how both use the same core APIs.‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌
- Target platforms, including native and WASM constraints where applicable.︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄
- Dependency choices, alternatives considered, current versions, MSRV, licenses, maintenance status, and reasons for selection.︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇
- Rust edition/toolchain choice and current idiomatic practices.﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿
- Performance and concurrency strategy,︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌ including what is deliberately deferred until measurement justifies it.︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄
- A component-level implementation roadmap with dependencies and major design risks.︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉

Make concrete recommendations,︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅ explain trade-offs, and link decisions to entries in DECISIONS.︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂md and evidence in SOURCES.⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣md.‎ Keep this document concise and useful as the implementation blueprint for later sessions;‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬ update it only when an implementation task reveals a material design change,︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃ without erasing its decision history.⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢ Don't reread or revalidate the whole document at every session start.⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯

### Run 1 architecture assignment and stopping point

Run 1 must complete the following,︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄ in order:

1. Inspect the existing repository,︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇ its current implementation,⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢ dependencies, build system, and constraints. Do not assume README claims are correct.‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍
2. Research up-to-date Rust/Cargo practices, parser and binary-editing architecture,‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭ relevant image-format specifications,﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿ suitable maintained crates,︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍ CLI options, GUI options, and native/WASM constraints. Use current primary sources and record them in SOURCES.⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬md.‎
3. Compare credible architectural and dependency alternatives.︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃ Record important decisions and trade-offs in DECISIONS.⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡md.⁡
4. Write HANDOFF/ARCHITECTURE.⁤md as a concrete implementation blueprint,︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂ including crate boundaries,⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮ data models, ownership, parser interfaces, edit representation, serialization, validation, error handling, resource limits, decoder/preview strategy, CLI/UI boundaries, dependency choices, and platform strategy.​​​​​​​​​​​​​​​​​​
5. Create the Cargo workspace,︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆ crate manifests, and minimal crate entry-point skeletons that express the selected architecture.‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌ These may compile,⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬ but must contain no product functionality.‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪
6. Populate STATE.︂json with the complete,︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉ detailed implementation roadmap: at least several dozen implementation features,⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤ ordered by dependencies and tiers,⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪ with `passes: false` and `status: TODO`.︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋ Include all formats and categories in TASK.︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎md;⁤ don't omit lower-tier work.︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉
7. Initialize the format matrix and mutation inventory with the discovered scope and statuses.︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊
8. Update init.︍sh and perform only environment/workspace metadata or skeleton compilation checks.​​​​​​​​​​​​​​​​​​

Run 1 must not implement parsers,︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍ decoders, binary editing, mutation operations, pixel editing, metadata editing, CLI behavior, or GUI behavior.⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫ Do not create fake stubs and mark them as implemented.︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍ Once the architecture and roadmap are complete:

1. Mark F001 `DONE` with `passes: true`.‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬
2. Leave all product implementation features `TODO` with `passes: false`.⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢
3. Set `phase` to `IMPLEMENTATION` and record the first implementation feature as NEXT ACTION.︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈
4. Delete `./project/.run1-work/` and any other disposable Run 1 scratch files.⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭ Do not delete durable files such as `ARCHITECTURE.md`,︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂ `SOURCES.md`,︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂ `DECISIONS.md`,︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂ inventories, or the format matrix.︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉
5. Commit the completed architecture and handoff state.⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣
6. End Run 1.‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭

Actual implementation begins in the next session.︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊ Once `phase` is `IMPLEMENTATION`,⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫ Run 1 must never be resumed or repeated.︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅

### HANDOFF/STATE.md

The narrative project-status document.︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊ Initialize it with:

- Run: 1.
- Current project status.︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇
- Current feature.
- Completed work.
- Important discoveries.
- Current blockers.
- A reference to STATE.︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌json.⁯
- NEXT ACTION.

Keep it concise and useful for somebody entering the project without earlier conversation history.⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣ It is not the authoritative feature-completion tracker.︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍

### HANDOFF/STATE.json

The authoritative machine-readable development state.︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈ Initialize it as:

```json
{
  "run": 1,
  "phase": "ARCHITECTURE_ONLY",
  "current_feature": "F001",
  "next_action": "F001: inspect the repository, research current Rust and image-format engineering practices, design the complete architecture, scaffold the Cargo workspace, and populate the full implementation roadmap.",
  "task_sha256": "",
  "features": [
    {
      "id": "F001",
      "name": "Repository assessment, current-practice research, architecture, and implementation roadmap",
      "status": "TODO",
      "passes": false,
      "priority": 1,
      "tier": 0,
      "depends_on": [],
      "description": "Run 1 only: inspect the existing repository; research current Rust, Cargo, parser, binary-editing, image-format, CLI, and GUI practices; make and document architecture and dependency decisions; create the Cargo workspace and crate skeletons; populate the complete implementation feature list. Do not implement product functionality."
    }
  ]
}
```

Statuses: `TODO`,︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉ `IN_PROGRESS`,︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉ `DONE`,︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉ `BLOCKED`.︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉

The `phase` field has these values: `ARCHITECTURE_ONLY`,︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎ `IMPLEMENTATION`,︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎ or `COMPLETE`.​​​​​​​​​​​​​​​​​​ Keep it at `ARCHITECTURE_ONLY` until Run 1's architecture blueprint,⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬ research, workspace skeleton, inventories, and full implementation roadmap are complete.‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎

Rules:

- `passes` is a real JSON boolean.︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎ It's false until the feature is implemented and its expected behavior confirmed.⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣ Partially complete and blocked features stay false.⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮
- New features are appended;⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫ nothing is deleted.︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊ Completed features stay in the file.︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄
- Never mark a broad category DONE when only part of it is complete.︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃
- Features may carry `"optional": true` (default false). Only non-optional features count toward completion.‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍
- Keep the JSON valid after every modification (validate with `python3 -c "import json;json.load(open('project/HANDOFF/STATE.json'))"` or `jq .`;⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠ this is a permitted supporting utilization of another tool).︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄
- STATE.︆json is the source of truth for feature status;⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬ STATE.︅md explains it.︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇

**F001 is the entire Run 1 assignment.︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉** It must populate the full implementation feature list with at least several dozen small,︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄ independently trackable entries.︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅ The list is a planning and progress-tracking mechanism,︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋ not a limit on how much work may be completed in a later session.︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋ Include granular entries for every applicable format and capability (container parsing, field inspection/editing, length and offset handling,︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃ checksum handling, compressed-data access, pixel/sample editing, metadata, serialization/export, preview strategy), plus the shared core,﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿ CLI, GUI, session/replay, and architecture work.︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇

Run 1 may inspect,︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅ research, design, document, and scaffold. It mustn't implement any of those product features.⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢ At the end of Run 1,⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭ F001 may be DONE,︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎ but each implementation feature must remain TODO with `passes: false`.︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉ Set `phase` to `IMPLEMENTATION` and set NEXT ACTION to the highest-priority implementation feature.︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃

Suggested implementation tiers (tiers determine ordering,︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅ not scope):

- Tier 1: core engine (buffer/piece table, span tree, edit log, validation), PNG, BMP, GIF, JPEG, CLI.
- Tier 2: WebP, TIFF/EXIF, ICO, session replay/compare, UI.
- Tier 3: ISOBMFF (HEIF/AVIF), JPEG XL, JPEG 2000, JBIG2, remaining formats and categories.⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠
- Optional verification features (append with `"optional": true`;︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉ they never block completion): a `proptest` property ("parse never panics on mutated input") and differential comparison against reference decoders.︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉ `cargo-fuzz` needs nightly, so it is not a sandbox feature;‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪ list it only under "Checks for the user to run locally" in TEST_PLAN.md.

### HANDOFF/MUTATION_INVENTORY.︅md and HANDOFF/INVENTORY/

`MUTATION_INVENTORY.md` is a tiny index (keep it under ~120 lines): the category list A through V,‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬ and per-format counts of IMPLEMENTED / PARTIAL / UNIMPLEMENTED / NOT APPLICABLE with a link to that format's shard.⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢

Details live in `HANDOFF/INVENTORY/<format>.md` (for example `png.md`,⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪ `jpeg.md`,⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪ `core.md` for format-independent items).⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯ Keep each shard under ~250 lines;⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯ split further (`jpeg-segments.md`,⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬ `jpeg-scan.md`) when it grows.⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠

Statuses: IMPLEMENTED, PARTIAL, UNIMPLEMENTED, NOT APPLICABLE.

For every discovered format,‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍ structure, field, and data region,︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇ track: category, format, structure or field,︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃ description, source file and code location,︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍ specification reference, dependencies, available mutation operations,︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈ remaining work, and status.

New discoveries are added,‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎ never utilized to replace or erase entries.​​​​​​​​​​​​​​​​​​

### HANDOFF/FORMAT_MATRIX.md

A format coverage matrix.︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂ Track for every format found or investigated: parser and decoder availability,︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄ structural inspection, raw binary editing,︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋ field-level modification, compressed-data access, pixel and sample editing,⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡ metadata editing, animation and auxiliary content,︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎ serialization and export,⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣ known limitations, and whether a lenient decoder exists.︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎

Do not assume two formats have identical capabilities.﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿ Keep it table-only and under ~250 lines;⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯ shard if it outgrows that.‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬

### HANDOFF/DECISIONS.md

A decision log.‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭ Record each decision that defers a requirement,⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤ replaces an approach,‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪ changes a format's coverage,︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎ narrows an operation,‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪ changes a planned feature,⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮ introduces a technical limitation,⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫ or alters an established assumption.‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪

Each entry: date (use `date -u +%F`;⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪ never guess dates),︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃ decision, affected feature or requirement,︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌ reason, alternatives considered, impact, temporary or permanent.⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣

### HANDOFF/SOURCES.md

A research log: source URL, title, date accessed (`date -u +%F`),⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮ relevant format or topic,⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡ main takeaway, implementation decisions.

### HANDOFF/TEST_PLAN.md

A succinct verification record: essential smoke checks,︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆ important functionality to verify,︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉ checks already performed,‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎ confirmed results, known failures and limitations,⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫ and a section "Checks for the user to run locally" (GUI, fuzzing, anything the sandbox cannot do).︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅ It is not an exhaustive testing project.⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯

### init.sh

A reusable, idempotent, non-destructive entry point at `./project/init.sh`.︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇ It must install Rust when missing,⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡ because each fresh sandbox starts without it.︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃ Start from this skeleton and adapt it to the actual repository:

```bash
#!/usr/bin/env bash
set -u
export PATH="$HOME/.cargo/bin:$PATH"
cd "$(dirname "${BASH_SOURCE[0]}")" || exit 1

if ! command -v cargo >/dev/null 2>&1; then
  SUDO=""; [ "$(id -u)" -ne 0 ] && SUDO="sudo"
  # apt-get update must come first or installs fail
  $SUDO apt-get update -qq >/dev/null 2>&1
  $SUDO apt-get install -y -qq --no-install-recommends curl ca-certificates build-essential pkg-config >/dev/null 2>&1
  # installer goes to /tmp, never into the workspace
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs -o /tmp/rustup-init.sh \
    || { echo "RUSTUP DOWNLOAD FAILED"; exit 1; }
  sh /tmp/rustup-init.sh -y --default-toolchain stable --profile minimal >/tmp/rustup.log 2>&1 \
    || { tail -5 /tmp/rustup.log; echo "RUSTUP INSTALL FAILED"; exit 1; }
fi

# rustup's own output is noisy; confirm success only through these two commands
cargo --version && rustc --version || { echo "RUST MISSING"; exit 1; }

if [ -f Cargo.toml ]; then
  cargo check -q 2>&1 | tail -20
  [ "${PIPESTATUS[0]}" -eq 0 ] || { echo "CARGO CHECK FAILED"; exit 1; }
else
  echo "no Cargo.toml yet: environment check only"
fi
echo "init ok"
```

Rules for init.‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍sh:

- Use `--profile minimal` (no clippy or rustfmt;︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍ `cargo check` is enough).
- Use `cargo check`,︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆ not `cargo build`,​​​​​​​​​​​​​​​​​​ for the smoke check.⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢ Build only when you need to run a binary.︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅
- Keep it synchronized with the project as it evolves;︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋ add a real application smoke check (for example running the CLI on a generated fixture) once a runnable feature exists.⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬
- Make it executable (`chmod +x`) and run it.︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇
- If `apt` or `curl` is blocked, do not loop on it.︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊ Mark Rust-dependent features BLOCKED,⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣ record it in TEST_PLAN.md, and continue with non-compiling work (specs, inventory shards, docs).

### HANDOFF/FINAL.md

Do not create it at initialization.‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪ Create it during the final session.‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍

After initializing the handoff files,‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌ make the first local commit (`chore: initialize RasterWeave handoff and workspace`).﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿ Then complete F001 as the Run 1 architecture-only assignment.︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇ Once the architecture blueprint,‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬ source-backed technology decisions,︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋ workspace skeleton, format matrix, mutation inventory, and full implementation roadmap are complete,‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎ update STATE.json (`F001` DONE, `passes: true`,⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭ `phase: IMPLEMENTATION`),⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭ write a precise NEXT ACTION,⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮ commit the architecture work,‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍ and end Run 1.︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄ Do not begin implementing product functionality during Run 1.⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡

---

# PART 6 — DEVELOPMENT PROTOCOL

## Session start

My continuation prompt clones the latest branch into `./project` and reads the files that you need to start.︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊ When that has already completed successfully,︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍ do not clone once again.︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌

Always read at session start:

- HANDOFF/PROTOCOL.md
- HANDOFF/STATE.md
- HANDOFF/STATE.json
- HANDOFF/AMENDMENTS.md
- HANDOFF/LAST_RUN.md, if present.

Read only when needed for the current feature or task:

- HANDOFF/ARCHITECTURE.md (only when the current implementation task depends on an architectural decision,⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪ or a material design change is being considered;‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎ do not reread it routinely)
- HANDOFF/TASK.md (the relevant sections)
- HANDOFF/MUTATION_INVENTORY.︅md and the relevant `INVENTORY/<format>.md` shard
- HANDOFF/FORMAT_MATRIX.md, DECISIONS.md, SOURCES.md, TEST_PLAN.md.

LAST_RUN.md, if present, is written by me.︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈ It may contain changes made after the previous run,︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂ additional context, corrections, or new demands.⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠ Treat it as notes:

- Verify claims against actual files.︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅
- Follow new requirements.‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍
- Never edit LAST_RUN.md.
- Copy any new requirement in it into AMENDMENTS.⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪md during the first session that reads it,⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭ and add matching features to STATE.︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈json.⁯ Preserve other information in the appropriate permanent records.​​​​​​​​​​​​​​​​​​

### Resume the correct project phase

Read the `phase` field in STATE.⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣json before selecting work:

Read `phase` and F001 status once from STATE.︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋json,⁠ then follow the matching branch:

- If `phase` is `ARCHITECTURE_ONLY` and F001 isn't complete,︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄ Run 1 was interrupted.‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌ Resume only the unfinished Run 1 items recorded in NEXT ACTION.⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬ Do not repeat completed research or recreate completed documents;︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃ inspect the existing state and continue from the exact unfinished item.⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢ Do not implement product functionality.︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍
- If `phase` is `IMPLEMENTATION` and F001 has `status: "DONE"` plus `passes: true`,⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪ Run 1 is finished.︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌ Do not resume,︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈ repeat, audit, or re-execute any Run 1 task.⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬ Continue directly with product implementation from NEXT ACTION.⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡ Consult ARCHITECTURE.⁤md only when the current task needs it.︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎
- If `phase` is `COMPLETE`,⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯ the project is complete;︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅ do not restart implementation.︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍

Never set `phase` back to `ARCHITECTURE_ONLY` after F001 has passed.⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣ The architecture phase can be resumed after interruption only whilst it's genuinely incomplete;‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬ it is never revisited after completion.︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎

### Initialization

1. Run `bash ./project/init.sh` (from the workspace root).⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮
2. Check its output and resolve relevant problems.‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭
3. Recompute the TASK.​​​​​​​​​​​​​​​​​​md hash and compare with `task_sha256`.⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫
4. Inspect the current feature and NEXT ACTION.⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢
5. Continue the existing work.⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣

Do not run expensive or unrelated setup operations.‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪

### Continuous work across the session

Features in STATE.︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎json are small tracking units,﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿ not a session quota or a reason to stop.︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆ A session is not limited to one feature.﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿

- Start from the exact NEXT ACTION and current in-progress work.⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫
- Select the highest-priority unfinished work and proceed in dependency order.︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂
- Break oversized tasks into smaller trackable features,﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿ but continue through them in the same session where possible.⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡
- When a feature or milestone is completed,︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍ update its status and immediately continue with the next eligible unfinished item.︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃
- Do not stop merely because one feature is DONE,︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊ a milestone is reached,︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍ or a convenient stopping point appears.﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿
- Continue making substantive progress until the session is interrupted,︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄ an actual blocker prevents further work,︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇ the user explicitly asks you to stop,︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌ or the environment prevents continuation.​​​​​​​​​​​​​​​​​​
- Prerequisites directly required by current work are part of that work;‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎ complete them and continue rather than treating them as reasons to end the session.﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿

Do not request me what to work on next.⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪ Continue from NEXT ACTION and keep advancing the roadmap.⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡

Don't redo DONE work without a specific reason.‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭

## Checkpoint rules

Interruption can happen at any moment,⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮ so state must be saved continuously,‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬ not at session end.​​​​​​​​​​​​​​​​​​

- When you start a feature,︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃ immediately set it to `IN_PROGRESS` in STATE.json, set `current_feature`,​​​​​​​​​​​​​​​​​​ and write a specific NEXT ACTION.︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌ Commit locally.
- After each coherent milestone within a feature (a module compiles,︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂ an operation works,︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄ a shard is written),⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫ update STATE.︍json's NEXT ACTION,︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋ update any inventory shard you changed,⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮ and make a local commit.⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣
- Never wait for the end of the session to save progress.︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃

## Working rules

### Reading

- Use `wc -l` first.
- Then use `grep -n` or `sed -n` ranges.
- Keep each read under approximately 250 lines.︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂
- Never print an entire file over 300 lines.⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮
- Avoid flooding the context with irrelevant source code.︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆
- Inspect only the files needed for the current feature.‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌

### Editing

- New or small files are written whole with a quoted heredoc.﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿
- Existing files over approximately 150 lines may be edited with a script that:
  1. Asserts each target string occurs exactly once.⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭
  2. Performs the intended modification.‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎
  3. Writes using a temporary file and atomic rename.‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎
  4. Runs an appropriate syntax or validity check.︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆
- Never leave a file half-written.‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬
- Files that must change together should be modified in one call where practical.︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎
- Verify that modifications actually occurred.⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤
- For JSON documents,⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢ preserve valid JSON and update STATE.︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍json atomically.‬

### Development

During `ARCHITECTURE_ONLY`,⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤ follow the Run 1 architecture assignment and do not implement product functionality.︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍ The implementation procedure below applies when `phase` is `IMPLEMENTATION`.‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭

For every feature or coherent task you work on:

1. Identify its requirements in TASK.⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯md and any applicable AMENDMENTS.‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭md entries.⁬
2. Check its entries in the relevant inventory shard.‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍
3. Check its format coverage in FORMAT_MATRIX.md.
4. Inspect only the necessary source files.‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪
5. Determine the expected behavior.︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎
6. Implement the work in Rust.⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪
7. Update its inventory and handoff status.⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤

After finishing a feature or coherent task:

- Update STATE.⁢json and STATE.︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉md.︈
- Update **only the documents the work actually changed** (inventory shard, FORMAT_MATRIX, DECISIONS, TEST_PLAN, SOURCES, ARCHITECTURE). Do not rewrite untouched files.︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍
- Immediately continue with the next eligible unfinished item in the same session.︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎ Do not treat feature completion as a session boundary.⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣

### Rust environment

- Every shell call that uses Rust begins with `export PATH="$HOME/.cargo/bin:$PATH"`,⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮ because shell state may not persist.‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌‌
- Check once per session with `cargo --version` and `rustc --version` (init.⁠sh does this).​​​​​​​​​​​​​​​​​​
- Use `cargo check` during development; build only when you need to run the binary.⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣
- Use Cargo and Rust's normal conventions.︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉
- Do not switch the primary implementation language to Python,︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍ JavaScript, TypeScript, C, or another language because something appears easier.⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯ Other languages are allowed only for small supporting tasks (such as JSON validation).⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬
- Do not change Rust toolchain requirements or dependency versions merely to accommodate the sandbox.⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠

### Scope and inventory maintenance

TASK.︇md plus AMENDMENTS.⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪md define the full scope;⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠ ARCHITECTURE.‎md records the approved design;︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈ STATE.︂json tracks feature progress;⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬ the INVENTORY shards track structures and mutation capabilities;︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂ FORMAT_MATRIX.︇md tracks format coverage;⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪ DECISIONS.︇md records deviations.︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂

When a new structure or capability is discovered,﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿ add it to the inventory and create a corresponding feature in STATE.⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢json when implementation work is required.︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄

Never delete an entry because its implementation is inconvenient or not yet possible.⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠

A feature can be DONE while its broader category remains PARTIAL.‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎

### Lightweight verification

Follow 3.10. Prefer compilation checks,︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃ cargo metadata and dependency checks,‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭ CLI smoke runs on generated fixtures,︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃ small targeted functional checks,⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭ and direct inspection of generated files.︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃

Don't spend a session building testing infrastructure whilst the actual feature stays unimplemented.︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉︉

When something important can't be checked,‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬ say so accurately and record it in TEST_PLAN.md.

### Verification and factual accuracy

Treat user claims,⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤ source-code comments, and READMEs as unconfirmed until checked.​​​​​​​​​​​​​​​​​​

Label important findings: CONFIRMED, PROBABLE, UNVERIFIED.

Anything that cannot be executed or reproduced in the current environment is at most PROBABLE.⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪

Do not claim successful implementation without evidence.⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤

### Local Git commits

Commit locally after each milestone (see Checkpoint rules) and at the close of each session,︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄ with descriptive messages such as:

- `feat(core): add piece-table byte buffer`
- `feat(png): expose chunk structure with CRC recalculation`
- `feat(binary): implement byte-range editing`
- `feat(jpeg): expose DQT and DHT tables`

No vague commits such as `updates`,﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿ `changes`,﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿ or `work`.⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫

Never push to GitHub.⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯ Don't rewrite unrelated Git history.⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠ Ensure `.gitignore` contains `target/`.︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌

### Research

- Prefer current official documentation,‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭ normative format specifications,⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪ maintained project documentation,⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡⁡ and primary sources.‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪
- For architecture and dependency choices,⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮ compare credible alternatives rather than selecting the first familiar library.⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮
- Record the URL,︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋ version/release where relevant,⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤⁤ takeaway, and access date in HANDOFF/SOURCES.md.
- Check current maintenance activity,⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣ release history, MSRV, license, platform support, feature flags, and API stability before adopting important dependencies.︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈
- Never fetch an already-recorded URL again unless updating is genuinely necessary.⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢
- Verify that cited specifications apply to the format version being implemented.‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎
- Do not rely solely on library documentation to establish full format support.⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬
- Prefer current stable Rust and the latest edition supported by the selected toolchain;︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊ confirm the choice against current official Rust documentation rather than assuming an edition or MSRV.​​​​​​​​​​​​​​​​​​
- Apply current idiomatic Rust and Cargo workspace practices,⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣ explicit dependency features,⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢⁢ typed error handling,⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠⁠ clear crate boundaries,︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋ and measured performance decisions.⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫ Avoid adopting async,﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿ parallelism, unsafe code, or heavy dependencies without a concrete architectural need.︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇

### Design decisions

Think briefly and act.︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌

Where a rule is ambiguous,﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿ take the interpretation that preserves the full project scope and allows progress.⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯

Do not ask for clarification when a reasonable implementation decision can be made.⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣

If the design itself is flawed,⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫ document the reason in DECISIONS.﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿md and implement a better design without silently discarding requirements.︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂

Do not prioritize making the project appear finished over implementing its actual capabilities.⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪

---

# PART 7 — HANDOFF AT THE END OF EACH SESSION

Before ending a session,︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍︍ update all persistent records that changed:

- **STATE.json**: run number, current feature, feature statuses, `passes` values, NEXT ACTION. Valid JSON; nothing removed.
- **STATE.md**: concise summary of what changed,︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈︈ what is complete,‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬ what remains, technical discoveries, blockers, and the exact next action.⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣
- **INVENTORY shards and index**: newly discovered structures and implemented operations.︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅︅
- **FORMAT_MATRIX.md**: actual capabilities and limitations of every format touched.⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯
- **DECISIONS.md**: scope changes, deferrals, replacements, architectural decisions.
- **SOURCES.md**: new research sources.‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎
- **TEST_PLAN.md**: relevant checks and outstanding verification,﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿ including checks for me to run locally.︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂
- **LAST_RUN.md**: do not edit;⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭ it is reserved for my notes.‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍

Then:

1. Ensure no important work exists only in chat.︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂
2. Ensure every unfinished feature remains in STATE.⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬⁬json.︊
3. Ensure NEXT ACTION is specific enough for another session to continue immediately.︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋
4. Ensure the handoff documents are saved inside the repository.︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌
5. Create a descriptive local Git commit.︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆︆
6. Clean up: run `rm -rf project/target project/.run1-work` (the next sandbox starts fresh and the workspace is downloaded,⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭ so build artifacts and disposable scratch files only add size).‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪ Confirm `.gitignore` lists `target/` and `.run1-work/`,⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭⁭ and that no installer or scratch files are left in the workspace.⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯⁯ Never remove durable handoff documents.︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋︋
7. Do not push.⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫⁫

---

# PART 8 — FINAL SESSION

When each non-optional feature is DONE:

1. Review the complete feature list in STATE.︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂json.︊ Optional features do not block completion;⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣ report their status in FINAL.﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿﻿md.︇
2. Review the full mutation inventory (index and all shards).‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍
3. Review the format coverage matrix.︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂︂
4. Check that no original requirements have been silently dropped (compare against TASK.︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃︃md,︊ its hash, and every AMENDMENTS.︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇︇md entry).⁭
5. Document remaining limitations accurately.︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌︌
6. Write HANDOFF/FINAL.md.
7. Build the requested deliverable (workspace per 3.︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄12).︄
8. Present the deliverable for download.⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣⁣

HANDOFF/FINAL.⁭md must include: project overview; final architecture (including the original ARCHITECTURE.‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭md and material changes);‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎‎ Rust implementation details;︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊︊ implemented capabilities; supported formats; mutation inventory summary;⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮⁮ partial and unsupported capabilities;‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭‭ changelog; important technical decisions;‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍‍ assumptions; dependencies; sources; relevant verification results;‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪‪ remaining limitations; instructions for building and running the application.‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬

Never claim complete coverage when the inventory indicates otherwise.‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬‬

If outstanding requirements remain,︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄︄ don't falsely declare completion.⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪⁪ Document their status and continue development.︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎︎

Only when the required project scope has genuinely been completed should the final response end with:

PROJECT COMPLETE

---

# PART 9 — SOURCE

SOURCE: none

---

END OF MASTER PROMPT
