// The deck's own markup for the places the host gives the slides page half: the controls of the
// ribbon slots, the Prepare show checklist, the side panels' and File pages' contents, the
// presenter cockpit, the format panel and the deck's work area (stage, notes, format pane). Built
// once when the deck's modules load (index.js imports this module first, so it runs before any
// module looks an element up); each place's draw then moves its part into the host's box
// (deckstate.js adopt). Each part is hidden or closed until then.
const PARTS = `
<!-- the controls of the deck's ribbon slots (manifest \`ribbon\`): each slot's draw adopts one -->
<select id="new" aria-label="New slide" hidden></select>
<select id="pick" aria-label="Insert output of a cell" hidden>
  <option value="">Output</option>
</select>
<select id="lay" aria-label="Layout" hidden></select>
<select
  id="rb-size"
  aria-label="Slide size"
  title="Resolution of the stage's pictures and of the exports"
  hidden
>
  <option value="fhd">Full HD (1920 &times; 1080)</option>
  <option value="4k">4K (3840 &times; 2160)</option>
</select>
<span id="rb-zoom" hidden>
  <button
    id="rb-zoom-out"
    type="button"
    title="Zoom out (Ctrl/Cmd -, a mouse wheel notch down)"
    aria-label="Zoom out"
    data-icon="zoom-out"
  ></button
  ><span id="rb-zoom-val" aria-live="polite">100%</span
  ><button
    id="rb-zoom-in"
    type="button"
    title="Zoom in (Ctrl/Cmd +, a mouse wheel notch up, a trackpad pinch)"
    aria-label="Zoom in"
    data-icon="zoom-in"
  ></button
  ><button id="rb-zoom-fit" type="button" title="Fit the slide (Ctrl/Cmd 0)" data-icon="scan-line">
    Fit
  </button>
</span>
<input
  id="rb-grid-pt"
  type="number"
  min="1"
  max="480"
  step="1"
  title="Grid spacing (pt)"
  aria-label="Grid spacing (pt)"
  hidden
/>
<!-- Prepare show checklist -->
<dialog id="prep">
  <h3>Prepare show</h3>
  <ol id="prep-rows"></ol>
  <div class="row">
    <button id="prep-continue" type="button" hidden>Continue</button
    ><button id="prep-close" type="button">Close</button
    ><button id="prep-start" type="button" disabled>Start presenting</button>
  </div>
</dialog>
<!-- the deck's side panels and File pages: the slides page half moves each into its box -->
<div id="thumbs" hidden></div>
<nav id="outline" hidden></nav>
<section id="comments" hidden>
  <input id="cm-new" placeholder="Add a comment" aria-label="New comment" autocomplete="off" />
  <div id="cm-list"></div>
</section>
<section id="a11y" hidden>
  <ul id="a11y-list"></ul>
  <b>Reading order</b>
  <ol id="a11y-order"></ol>
</section>
<div id="bs-new" hidden>
  <h2>New deck</h2>
  <p>Create an empty deck in this folder and open it.</p>
  <div id="new-row" class="row">
    <select id="new-template" aria-label="Template of the new deck"></select>
    <input
      id="new-template-other"
      placeholder="template path or web address"
      aria-label="Template path or web address"
      hidden
    />
    <input id="new-name" placeholder="new-deck.md" aria-label="New deck name" /><button
      id="new-go"
      type="button"
    >
      New deck
    </button>
  </div>
</div>
<div id="bs-open" hidden>
  <h2>Open</h2>
  <button id="open-browse" type="button" hidden>Browse…</button>
  <div id="open-list"></div>
</div>
<div id="bs-export" hidden>
  <h2>Export</h2>
  <div class="bs-split">
    <ul id="bs-formats">
      <li>
        <span
          ><b>PDF</b
          ><small>One page per slide, with the cells' outputs as they are shown.</small></span
        ><button type="button" data-export="pdf">Export</button>
      </li>
      <li>
        <span
          ><b>HTML</b
          ><small>One self-contained file that plays the deck in any browser.</small></span
        ><button type="button" data-export="html">Export</button>
      </li>
      <li>
        <span
          ><b>PowerPoint</b
          ><small>A .pptx deck; items PowerPoint cannot draw become pictures.</small></span
        ><button type="button" data-export="pptx">Export</button>
      </li>
      <li>
        <span
          ><b>Notebook</b
          ><small
            >A Jupyter notebook: slide text as markdown, code cells with their outputs.</small
          ></span
        ><button type="button" data-export="ipynb">Export</button>
      </li>
      <li>
        <span
          ><b>Handout PDF</b><small>Each slide with its speaker notes underneath.</small></span
        ><button type="button" data-export="handout">Export</button>
      </li>
      <li>
        <span
          ><b>Slide images</b
          ><small>Every slide as a PNG at the deck's size (Full HD or 4K), zipped.</small></span
        ><button type="button" data-export="images">Export</button>
      </li>
      <li>
        <span
          ><b>Markdown + images</b
          ><small>The deck text with each output as an image or text, zipped.</small></span
        ><button type="button" data-export="markdown">Export</button>
      </li>
      <li data-workspace hidden>
        <span
          ><b>Workspace bundle</b
          ><small>The whole workspace as one .skydebundle file.</small></span
        ><button type="button" data-export="bundle">Export</button>
      </li>
      <li data-workspace hidden>
        <span
          ><b>Render slides for review</b
          ><small>Write one picture per slide into the workspace's .skyde/renders.</small></span
        ><button type="button" data-export="renders">Export</button>
      </li>
    </ul>
    <figure id="bs-preview">
      <figcaption>The current slide</figcaption>
    </figure>
  </div>
</div>
<!--
  presenter window layout (window slides.presenter): current slide, next preview, notes, timer,
  kernel state
-->
<div id="presenter">
  <section id="pv-main">
    <div id="pv-cur" class="pv-frame"></div>
    <pre id="notes"></pre>
  </section>
  <aside>
    <h2>Next</h2>
    <div id="pv-next" class="pv-frame"></div>
    <div id="timer">00:00</div>
    <div id="pv-pos"></div>
    <div id="pv-status">
      <span id="pv-dot" class="light"></span><span id="pv-state"></span><span id="pv-cpu"></span
      ><span id="pv-gpu"></span>
    </div>
  </aside>
</div>
<!-- the colour panel popup: opened from the format pane or by another panel's colour field -->
<div id="fmt-panel" hidden>
  <div id="fmt-main">
    <div class="row" id="fmt-tabs" hidden>
      <button type="button" data-t="solid">Solid</button
      ><button type="button" data-t="grad">Gradient</button
      ><button type="button" data-t="img">Image</button>
    </div>
    <div id="fmt-grad" hidden>
      <span id="gr-prev"></span><button type="button" id="gr-a" title="Start colour"></button
      ><button type="button" id="gr-b" title="End colour"></button
      ><select id="gr-ang" aria-label="Angle">
        <option>0</option>
        <option>45</option>
        <option selected>90</option>
        <option>135</option>
        <option>180</option>
        <option>270</option></select
      ><button type="button" id="gr-ok">Apply</button>
    </div>
    <div id="fmt-img" hidden>
      <input
        id="bg-path"
        type="text"
        placeholder="image path next to the deck"
        aria-label="Background image path"
        spellcheck="false"
      /><button type="button" id="bg-pick">Choose from Files&hellip;</button
      ><select id="bg-size" aria-label="Image size">
        <option value="cover">Cover</option>
        <option value="contain">Contain</option></select
      ><span class="drop">or drop an image here</span
      ><input id="bg-file" type="file" accept="image/*" hidden />
    </div>
    <div id="fmt-bgx" hidden>
      <span>Text</span><button type="button" data-tx="light">Light</button
      ><button type="button" data-tx="dark">Dark</button
      ><button type="button" id="bg-all">Apply to all slides</button
      ><button type="button" id="bg-reset">Reset to theme</button>
    </div>
    <h3>Theme colours</h3>
    <div id="fmt-theme"></div>
    <h3>Standard colours</h3>
    <div id="fmt-std"></div>
    <div class="row">
      <button type="button" id="fmt-auto">Automatic</button
      ><button type="button" id="fmt-more">More colours&hellip;</button>
    </div>
  </div>
  <div id="fmt-pick" hidden>
    <div id="pk-sv" tabindex="0" role="slider" aria-label="Saturation and brightness">
      <i></i>
    </div>
    <div id="pk-hue" tabindex="0" role="slider" aria-label="Hue"><i></i></div>
    <div class="row">
      <span id="pk-prev"></span
      ><input id="pk-hex" aria-label="Hex colour" maxlength="7" spellcheck="false" /><button
        type="button"
        id="pk-eye"
        hidden
      >
        Eyedropper
      </button>
    </div>
    <div class="row">
      <button type="button" id="pk-ok">Apply</button
      ><button type="button" id="pk-cancel">Cancel</button>
    </div>
  </div>
</div>
<!-- the deck's work area, which the Deck view adopts into its home-view box: the stage over the
     speaker notes, the format pane docked right while an item is selected with the grip that sets
     its width, the image file picker and the gauges overlay -->
<div id="deck-root" hidden>
  <div class="deck-main">
    <!-- the stage: a fixed 1920x1080 canvas scaled into the viewport by nav.js fit() -->
    <div id="viewport">
      <div id="canvas"><div id="stage"></div></div>
      <div id="loading" hidden>Loading deck&hellip;</div>
    </div>
    <!-- speaker notes (Edit mode) -->
    <div id="notes-pane">
      <textarea
        id="notes-ed"
        rows="1"
        placeholder="Click to add speaker notes"
        aria-label="Speaker notes"
        spellcheck="true"
      ></textarea>
    </div>
  </div>
  <div
    id="fmt-grip"
    role="separator"
    aria-orientation="vertical"
    aria-label="Resize the format pane"
    tabindex="0"
    title="Drag or use the arrow keys to resize the format pane; double-click resets it"
    hidden
  ></div>
  <aside id="fmt" role="toolbar" aria-label="Format" hidden>
    <div class="fhead">
      <b>Format</b
      ><button id="fmt-x" type="button" title="Close the format pane (Esc)" aria-label="Close">
        &times;
      </button>
    </div>
    <section id="fmt-custom" class="grp" aria-label="Theme" hidden></section>
    <span id="fmt-bgb" class="grp" role="group" aria-label="Slide" hidden
      ><button
        type="button"
        id="fmt-bg"
        aria-haspopup="true"
        title="Background and text colour of this slide"
      >
        Background&hellip;
      </button></span
    ><span id="fmt-arr" class="grp" role="group" aria-label="Arrange"
      ><button
        type="button"
        data-m="arr"
        aria-haspopup="menu"
        title="Order, align, distribute, group"
      >
        Arrange &#9662;</button
      ><button
        type="button"
        data-m="app"
        aria-haspopup="menu"
        title="When the item appears while presenting"
      >
        Appear &#9662;</button
      ><button
        type="button"
        id="fmt-cellb"
        data-m="cell"
        aria-haspopup="menu"
        title="Background, border, corners and code size of the cell"
        hidden
      >
        Cell &#9662;
      </button></span
    ><span id="fmt-codesize" class="grp" role="group" aria-label="Code size" hidden
      ><select id="fmt-code-size" title="Code size of the selected cells (px)"></select></span
    ><span id="fmt-gauges" class="grp" role="group" aria-label="Gauges overlay" hidden
      ><select id="fmt-gauges-style" title="Look of the gauges overlay" aria-label="Gauges style">
        <option value="strip">Strip</option>
        <option value="compact">Compact</option>
        <option value="full">Full</option></select
      ><label class="pos"
        >Dial<input
          id="fmt-gauges-size"
          type="number"
          min="1"
          step="1"
          placeholder="auto"
          title="Dial diameter in slide pixels; empty takes the style's own"
          aria-label="Dial size" /></label></span
    ><span id="fmt-shape" class="grp" role="group" aria-label="Shape" hidden
      ><button type="button" id="fmt-fill" title="Fill">Fill &#9662;</button
      ><button type="button" id="fmt-line" title="Outline">Outline &#9662;</button
      ><select id="fmt-w" title="Outline width (px)" aria-label="Outline width">
        <option>1</option>
        <option>2</option>
        <option>3</option>
        <option>4</option>
        <option>6</option>
        <option>8</option></select
      ><button type="button" data-f="dash" title="Dashed outline">- -</button></span
    ><span id="fmt-opacity" class="grp" role="group" aria-label="Opacity" hidden
      ><input
        id="fmt-op-range"
        type="range"
        min="0"
        max="100"
        step="5"
        title="Opacity (%)"
        aria-label="Opacity slider" /><input
        id="fmt-op"
        type="number"
        min="0"
        max="100"
        step="5"
        title="Opacity (%)"
        aria-label="Opacity (%)" /></span
    ><span id="fmt-pos" class="grp" role="group" aria-label="Position and size" hidden
      ><label class="pos"
        >X<input
          id="fmt-pos-x"
          type="number"
          step="0.1"
          title="Left edge, in points from the slide centre"
          aria-label="Left edge, in points from the slide centre" /></label
      ><label class="pos"
        >Y<input
          id="fmt-pos-y"
          type="number"
          step="0.1"
          title="Top edge, in points from the slide centre"
          aria-label="Top edge, in points from the slide centre" /></label
      ><label class="pos"
        >W<input
          id="fmt-pos-w"
          type="number"
          step="0.1"
          title="Width (pt)"
          aria-label="Width (pt)" /></label
      ><label class="pos"
        >H<input
          id="fmt-pos-h"
          type="number"
          step="0.1"
          title="Height (pt)"
          aria-label="Height (pt)" /></label
      ><label class="pos"
        >R<input
          id="fmt-pos-r"
          type="number"
          step="0.1"
          title="Rotation (degrees)"
          aria-label="Rotation (degrees)" /></label></span
    ><span id="fmt-text"
      ><span class="grp" role="group" aria-label="Font"
        ><select id="fmt-font" title="Font"></select></span
      ><span class="grp" role="group" aria-label="Size"
        ><button type="button" data-f="size-" title="Smaller">&minus;</button
        ><input
          id="fmt-size"
          type="number"
          min="2"
          max="400"
          step="1"
          title="Size (pt)"
          aria-label="Size (pt)"
        /><button type="button" data-f="size+" title="Larger">+</button
        ><button
          type="button"
          id="fmt-size-default"
          title="Back to the size the layer below gives"
        >
          Default
        </button></span
      ><span class="grp" id="fmt-colors" role="group" aria-label="Colour"
        ><button
          type="button"
          id="fmt-color"
          title="Text colour"
          aria-haspopup="true"
          aria-expanded="false"
        >
          <b>A</b><i></i>&#9662;
        </button></span
      ><span class="grp" role="group" aria-label="Style"
        ><button type="button" data-f="bold" title="Bold (Cmd/Ctrl+B)"><b>B</b></button
        ><button type="button" data-f="italic" title="Italic (Cmd/Ctrl+I)"><i>I</i></button
        ><button type="button" data-f="underline" title="Underline (Cmd/Ctrl+U)">
          <u>U</u></button
        ><button type="button" data-f="strike" title="Strikethrough"><s>S</s></button
        ><button type="button" data-f="sub" title="Subscript">x<sub>2</sub></button
        ><button type="button" data-f="sup" title="Superscript">x<sup>2</sup></button></span
      ><span class="grp" role="group" aria-label="Paragraph"
        ><button type="button" data-a="align" data-v="left" title="Align left">
          <svg viewBox="0 0 14 14" width="14" height="14" aria-hidden="true">
            <line x1="1" x2="13" y1="3" y2="3" />
            <line x1="1" x2="9" y1="6" y2="6" />
            <line x1="1" x2="13" y1="9" y2="9" />
            <line x1="1" x2="9" y1="12" y2="12" />
          </svg></button
        ><button type="button" data-a="align" data-v="center" title="Align center">
          <svg viewBox="0 0 14 14" width="14" height="14" aria-hidden="true">
            <line x1="1" x2="13" y1="3" y2="3" />
            <line x1="3" x2="11" y1="6" y2="6" />
            <line x1="1" x2="13" y1="9" y2="9" />
            <line x1="3" x2="11" y1="12" y2="12" />
          </svg></button
        ><button type="button" data-a="align" data-v="right" title="Align right">
          <svg viewBox="0 0 14 14" width="14" height="14" aria-hidden="true">
            <line x1="1" x2="13" y1="3" y2="3" />
            <line x1="5" x2="13" y1="6" y2="6" />
            <line x1="1" x2="13" y1="9" y2="9" />
            <line x1="5" x2="13" y1="12" y2="12" />
          </svg></button
        ><button type="button" data-a="align" data-v="justify" title="Justify">
          <svg viewBox="0 0 14 14" width="14" height="14" aria-hidden="true">
            <line x1="1" x2="13" y1="3" y2="3" />
            <line x1="1" x2="13" y1="6" y2="6" />
            <line x1="1" x2="13" y1="9" y2="9" />
            <line x1="1" x2="13" y1="12" y2="12" />
          </svg></button></span
      ><span class="grp" role="group" aria-label="Vertical"
        ><button type="button" data-a="valign" data-v="top" title="Align top">
          <svg viewBox="0 0 14 14" width="14" height="14" aria-hidden="true">
            <rect x="1" y="1" width="12" height="12" rx="1" fill="none" />
            <line x1="4" x2="10" y1="3" y2="3" />
          </svg></button
        ><button type="button" data-a="valign" data-v="middle" title="Align middle">
          <svg viewBox="0 0 14 14" width="14" height="14" aria-hidden="true">
            <rect x="1" y="1" width="12" height="12" rx="1" fill="none" />
            <line x1="4" x2="10" y1="7" y2="7" />
          </svg></button
        ><button type="button" data-a="valign" data-v="bottom" title="Align bottom">
          <svg viewBox="0 0 14 14" width="14" height="14" aria-hidden="true">
            <rect x="1" y="1" width="12" height="12" rx="1" fill="none" />
            <line x1="4" x2="10" y1="11" y2="11" />
          </svg></button></span
    ></span>
  </aside>
  <input id="file-in" type="file" accept="image/*" hidden />
  <div id="overlay"></div>
  <!-- the deck's drop-down menus (menus.js), anchored on the ribbon control that opens them -->
  <div id="menu" role="menu" hidden></div>
</div>
`;

const parts = document.createElement("template");
parts.innerHTML = PARTS;
document.body.append(parts.content);
