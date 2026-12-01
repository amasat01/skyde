"""The plot theming setup snippet runs clean in a kernel and never warns."""

import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
JS = (
    'import("./frontend/plots.js").then((m) => process.stdout.write(m.plotSetup({ fg: "#112233", '
    'muted: "#445566", accents: ["#aa0000", "#00aa00"], font: "NoSuchThemeFont" })))'
)


def test_setup_snippet_runs_clean_and_never_warns_about_a_missing_font():
    code = subprocess.run(
        ["node", "-e", JS], cwd=ROOT, capture_output=True, text=True, check=True
    ).stdout
    probe = code + (
        "import matplotlib\nmatplotlib.use('Agg')\nimport matplotlib.pyplot as plt\nfig, ax = "
        "plt.subplots(); ax.set_title('x'); fig.savefig('/dev/null', format='png')\n"
        "print(matplotlib.rcParams['text.color'], matplotlib.rcParams['font.family'])\n"
    )
    r = subprocess.run([sys.executable, "-W", "error", "-c", probe], capture_output=True, text=True)
    assert r.returncode == 0 and r.stderr == "", r.stderr
    assert r.stdout.split()[0] == "#112233" and "NoSuchThemeFont" not in r.stdout
