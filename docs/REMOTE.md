# First run on a remote host

A five-minute checklist for the first session on a remote Linux machine (for example a GPU box behind a VPN).
Everything below is also what to check when a remote session misbehaves.

## On the host (once)
1. `tmux -V` prints a version (the kernel and the terminal live in a tmux session `skyde-<session>`).
2. A Python environment with Jupyter's kernel: `<python> -m pip install ipykernel` (any env: conda, venv, system).
3. Optional, for the GPU gauges: `nvidia-smi` works.

## On the Mac (once per host)
4. `ssh <alias>` works from a terminal, with the alias in `~/.ssh/config` (this also trusts the host key; the app
   refuses unknown host keys). Password and keyboard-interactive prompts are shown in the page.

## In the app
5. `make run DECK=<deck>.md`, open the status pill, pick the alias, pick the Python (the list shows which ones have
   ipykernel) or type its path, then Connect. The pill turns green ("idle").
5a. A deck can state the host, Python and folder itself (`kernel: {host: ..., python: ..., folder: ...}` in its front matter): the sheet then opens filled in, and the pill shows the folder the kernel runs in.
5b. Pick the project folder (Folder field, Browse...): cells and the terminal run there, and `import mymodule` finds the .py files in it.
6. Run `import socket; socket.gethostname()`: it prints the host's name, not the Mac's.
7. Gauges (`g`): CPU with the host's core count, memory, and one gauge pair per GPU.
8. Terminal (`t`): a shell on the host inside `skyde-<session>:shell`.
9. Media: `import os, matplotlib.pyplot as plt; plt.plot([1, 3, 2]); plt.savefig(os.environ["SKYDE_OUTPUTS"] + "/fig.png")`
   → the figure appears in a `{media}` block.
10. Network drop: turn Wi-Fi off for ~10 s while idle, then on. The banner shows the reconnect, and a variable
    defined before (`x`) is still there afterwards. A cell that was running during the drop is marked lost.
11. Prepare show (button "Prepare"): every row green before a talk.

## Afterwards
12. Quitting SkyDE (or stopping `skyde-host` with Ctrl-C) shuts the kernel down and ends its tmux session on the
    host. Disconnect in the popover keeps the kernel for the next connect (same session name); "Shut down kernel"
    ends it without quitting. A kernel left by a crash is found again at the next connect.
