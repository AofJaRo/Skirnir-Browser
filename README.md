# Skirnir (`skr`): automated browser testing for AI agents and the command line

<p align="center"><img src="assets/skirnir-256.png" width="160" alt="Skirnir logo: a blue eye in a gold ring with a halo and two small wings"></p>

In Norse myth, Skírnir is the god Freyr's trusted messenger, who goes on errands for him and reports back. `skr` is the short alias and accepts every command `skirnir` does.

Skirnir lets an AI agent, or you, test web apps from the command line. It drives Edge or Chrome headless by default, so no window covers your screen while tests run.

- **AI-friendly:** `snapshot` turns a page into a short text list of elements with refs, so an agent can act without screenshots.
- **Checkable:** `expect` commands and exit codes say whether a step passed.
- **Repeatable:** save the steps as a script and get a Markdown and JUnit report, with no AI needed to rerun it.
- **Guarded:** buttons that look like they change data are blocked until `--yes`.

The idea of element refs and waiting for the page to settle comes from the [Ardia](https://github.com/ardia-browser/ardia) CLI. The code is written from scratch.

## Install

You need Rust and Edge or Chrome. Skirnir is built and tested on Windows only.

```powershell
cargo install --path .
```

To find it in the Start menu as the `Skirnir` app (run once):

```powershell
powershell -ExecutionPolicy Bypass -File assets\install-shortcut.ps1
```

## Quick start

```powershell
skirnir open https://your-app.example.com
skirnir snapshot
skirnir click e5
skirnir save            # save the file open in the tab, such as a PDF
skirnir close
```

`snapshot` lists the elements on the page, each with a `ref` for later commands. Refs stay valid until the next snapshot or page change.

## Testing with an AI agent

Skirnir has no AI built in. Any agent that can run shell commands, such as Claude Code, can drive it. Give it instructions like these:

```text
Test the sign-up form at http://localhost:3000 with the skr CLI.
Run `skr help` first. Use `skr open`, then `skr snapshot` to find elements.
After each step, check the result with `skr expect`.
Ask me before adding --yes.
Finish by writing the steps as a .skr script and running it with `skr run`.
In the script, use text=, label= or css= targets, because refs change between runs.
```

The loop is `snapshot`, act, `expect`. Once the script passes, `skr run` repeats the test without the agent.

## Targets

| Form | Use for |
|---|---|
| `e5` | A ref from `snapshot` |
| `ui5=Button[text=Save]` | A UI5 control by type and property |
| `ui5=Input[label=Supplier]` | A UI5 field by its label |
| `ui5=Button[id=btnGo]` | The last part of a view ID (no prefix needed) |
| `text=Search`, `label=Plant`, `css=#id` | Any web page |

A target that matches more than one element is an error. Skirnir does not pick one for you.

## Log in once, then work in the background

Skirnir never types your password. You log in yourself in a visible window.

```powershell
skirnir open https://your-app.example.com --headed
```

After logging in, hide the window. Cookies carry over.

```powershell
skirnir hide
```

To reuse the login later, save it, then open with `skirnir open <url> --auth staging`.

```powershell
skirnir auth save staging
```

Files in `~/.skirnir/auth/` hold session cookies. Anyone who has one can act as you. Delete it with `skirnir auth delete staging`.

For internal systems whose certificate does not validate, add `--insecure` to `open`.

## Uploads and tabs

```powershell
skirnir upload label=Attachment invoice.pdf --yes   # no file picker window
skirnir tab                                         # list tabs
skirnir tab 2                                       # switch to tab 2
```

`upload` needs `--yes` because the file leaves your computer. The target can be the file input, its label, or a container around it.

Elements inside open shadow roots work with `text=`, `label=`, `css=` and refs. Closed shadow roots are not supported, and the button guard cannot read the text inside them, so take care when clicking a container around one.

## Buttons that change data

Clicking a button whose text contains a word such as Save, Post, Delete, Approve, บันทึก or อนุมัติ is blocked (exit code 4) until you add `--yes`. The built-in word list is in [src/policy.rs](src/policy.rs).

Add your own words to `~/.skirnir/risky-words.txt`, one per line. The file can only add words. Save it as UTF-8. If Skirnir cannot read it, every click is blocked until you fix it.

This is a safety net, not a permission system. `eval`, an icon button with no tooltip, or a word that is not on the list all get through.

## Test scripts

Each line is one command. `${NAME}` reads an environment variable.

```
fill ui5=Input[label=Supplier] ${SUPPLIER}
click ui5=Button[text=Go]
expect text "Orders for"
expect no-errors
```

```powershell
skirnir run test.skr --report report
```

You get `report.md`, `junit.xml` and a screenshot of each failure. Add `--keep-going` to continue after a failure. See [examples/](examples/).

## Double-click

Double-clicking `skirnir.exe` or `skr.exe` opens a visible browser window in a separate session named `window`. Page dialogs are left for you to answer, and double-clicking again brings the same window to the front. You can drive it with `--session window`. Typing `skr` alone in a terminal still prints the help.

## All commands

Run `skirnir help`. Exit codes: 0 ok, 1 failed, 2 usage, 3 no session, 4 blocked.

## Limitations

- Sessions started by command turn off site isolation so that cross-origin iframes can be controlled. Do not use them to open sites you do not trust.
- The double-click window keeps Edge's normal protections, so it cannot control cross-origin iframes. Its login is lost when you close it.
- `show` and `hide` carry over only cookies and the URL. `localStorage`, `sessionStorage` and unsaved form input are lost.
- There are no helpers for complex widgets such as virtualised tables or lookup dialogs.
- The background process exits after 30 minutes without a command, unless a visible window is still open.
- A new popup starts collecting console and network errors at the next command, so its earliest errors may be missed.
- `expect no-errors` counts every HTTP status of 400 or higher, including 401 during single sign-on and a missing favicon. Run `clear-logs` after logging in.
- Parts of `skirnir help` and the start page are in Thai.

## Development

```powershell
cargo test
```

The tests need Edge or Chrome and run headless.

## License

[MIT](LICENSE)
