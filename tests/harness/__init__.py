"""The test harness: a planted machine, the host as a process, and what sits between it and a page.

Tests drive the host only through its wire (HTTP, the page socket) and the files it leaves, so one
setting (`SKYDE_HOST_CMD`) points the whole suite at another build of the host.
"""
