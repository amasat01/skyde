---
title: Live code demo
layout: title
template: ../assets/templates/hexagonal-tech/hexagonal-tech.pptx
footer: Live code demo
page_numbers: true
---
# Live code on slides
Run it on the remote machine, right here

---

# Default layout

A heading and some body text.

- cells stay live while they move between slides
- press `g` for the gauges, `c` for the toolbar

<!-- Speaker notes: this is the default layout. -->

---
layout: two-cols
---
# Training
::left::
A picture on the left, a live cell on the right.

![](fig.png)
::right::
```{code-cell} python
:id: train
import time
for i in range(5):
    print("step", i)
    time.sleep(0.5)
```
<!-- Same cell id as the next slide: it morphs and keeps its output. -->

---
layout: code
---
# Training
```{code-cell} python
:id: train
import time
for i in range(5):
    print("step", i)
    time.sleep(0.5)
```

---

# Composed
```{code-cell} python
:id: train
:x: 24
:y: 47
:w: 36
:h: 36
:show: code
import time
for i in range(5):
    print("step", i)
    time.sleep(0.5)
```
```{output} train
:x: 62
:y: 47
:w: 17
:h: 24
```
```{gauges}
:x: 30
:y: 6
:w: 46
```
<!-- Code, its output and the gauges, each placed on its own. -->

---

# Machine load
```{gauges}
```
<!-- Gauges from the remote metrics agent. -->
