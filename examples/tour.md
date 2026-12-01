---
title: Queue latency tour
layout: title
template: skyline.pptx
footer: Queue latency tour
page_numbers: true
---
# Queue latency under load
A short tour of live slides: code, maths and diagrams in one deck

---

# What this deck shows

- **Slides are Markdown**: one file, `---` between slides
- **Cells are live**: they run in a kernel on this machine or a remote one
- **Output stays on the slide**: plots, tables and text land next to the code
- Press `g` for the gauges, `p` for the presenter window

<!-- Speaker notes: the whole deck is plain text and works with git. -->

---
layout: code
---
# Simulating a queue
```{code-cell} python
:id: sim
:x: 6
:y: 24
:w: 40
:h: 64
import numpy as np
import matplotlib.pyplot as plt

rng = np.random.default_rng(7)
load = np.linspace(0.1, 0.95, 40)
# mean wait of an M/M/1 queue, with noise
wait = load / (1 - load) + rng.normal(0, 0.15, 40)

plt.figure(figsize=(6.4, 4.6))
plt.plot(load, wait, "o-", ms=3)
plt.xlabel("utilisation")
plt.ylabel("mean wait (service times)")
plt.show()
```
```{output} sim
:x: 50
:y: 24
:w: 44
:h: 64
```
<!-- Press Shift+Enter in the editor to run the cell again. -->

---
layout: two-cols
---
# Two columns
::left::
Each worker pulls jobs from a shared queue.

- the arrival rate is $\lambda$
- the service rate is $\mu$
- utilisation is $\rho = \lambda / \mu$

::right::
| utilisation | mean wait |
|:--|--:|
| 0.50 | 1.0 |
| 0.80 | 4.0 |
| 0.90 | 9.0 |
| 0.95 | 19.0 |

---

# Why waits explode

For a single server with Poisson arrivals and exponential service, the mean wait in the queue is

$$W_q = \frac{\rho}{1-\rho}\cdot\frac{1}{\mu}$$

and it grows without bound as $\rho \to 1$. Halving the headroom doubles the wait.

---
# One request, end to end

```mermaid
flowchart LR
  A([Client]) --> B[Load balancer]
  B --> C[(Queue)]
  C --> D[Worker 1]
  C --> E[Worker 2]
  D --> F[Store]
  E --> F
```
