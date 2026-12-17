// Checkflat report template (Sprint 5; layout from the client's answers of 2026-10-13, D-025).
// Cover, then the open observations as a continuous list ordered by reference (fraction, then
// number; D-030, replacing "newest first"), several per page. Per
// observation: the header (project name, plan title), the ID and the plan row (crop with the
// labelled pin beside the overview with the crop outlined in red) stay together on one page; the
// description is never split; the photos follow two per row (Martín's decision of 2026-10-26,
// D-029, replacing the single column of D-025: three photos are a row of two and a row of one),
// each with its caption under it, a row never split across pages; rows may flow to the next page.
// Page x/y in the footer.
// Content arrives as JSON in sys.inputs.data (see data.rs); images are virtual files under img/.
#import sys: inputs
#let data = json(bytes(inputs.data))
#let L = data.labels

#let blue = rgb("#143c78")
#let frame = rgb("#1a73c7")
#let W = 80mm // width of each snapshot and of a landscape photo
#let PHOTO_H = 70mm // tallest photo (portrait photos are narrower than W)
#let GUTTER = 6mm // between the two columns, of the plan row and of the photo rows
// A kept-together block taller than this may break after all: unbreakable, it would overflow the
// page (the body is 261 mm) and be clipped.
#let KEEP_MAX = 150mm
// A closed entry (header, crop, text) is kept whole up to this height, which is nearly the page
// body: two of them fit a page, and only a longer one is allowed to break (D-033).
#let KEEP_MAX_CLOSED = 240mm

#set page(paper: "a4", margin: (x: 20mm, top: 18mm, bottom: 18mm), footer: context [
  #set text(9pt, fill: luma(110))
  #h(1fr) #counter(page).display("1/1", both: true)
])
#set text(font: "Liberation Sans", size: 10.5pt, lang: data.lang, region: data.region)
#set par(justify: true, leading: 0.65em)

// ---- cover (provisional: no logo); the visit line and the attendees (only when someone is named)
// say which visit it is (D-032); the fractions line says which apartments the report covers
// (D-030); what this visit closed is listed under it ----
#v(70mm)
#text(size: 24pt, weight: "bold", fill: blue)[#data.title]
#v(8mm)
#text(size: 16pt)[#data.project.name]
#if data.project.address != "" [
  #v(1mm)
  #text(size: 12pt, fill: luma(90))[#data.project.address]
]
#v(6mm)
#text(size: 11pt)[#L.date: #data.date]
#v(1mm)
#text(size: 11pt)[#L.fractions: #data.fractions]
#if data.visit != none [
  #v(1mm)
  #text(size: 11pt)[#data.visit.label]
  #if data.visit.attendees != "" [
    #v(1mm)
    #text(size: 11pt)[#L.attendees: #data.visit.attendees]
  ]
]
#if data.observations.len() == 0 [
  #v(12mm)
  #text(fill: luma(110))[#L.no_observations]
]
#if data.closed_here.len() > 0 [
  #v(10mm)
  #text(size: 12pt, weight: "bold")[#data.closed_here_title]
  #v(2mm)
  #set par(justify: false)
  #for c in data.closed_here [
    #block(spacing: 1.6mm)[#text(weight: "bold")[#c.ref] #h(2mm) #text(fill: luma(90))[#c.plan_title] #h(2mm) #c.text]
  ]
]

// ---- helpers ----
#let rule = line(length: 100%, stroke: 1pt + black)
#let label(s) = text(style: "italic", fill: luma(80))[#s:]

// Kept on one page, unless taller than KEEP_MAX.
#let keep(body, max: KEEP_MAX) = layout(size => {
  let h = measure(width: size.width, body).height
  block(width: 100%, breakable: h > max, body)
})

// Pin with the app's marker label ("3", "PC-01"), its tip on (px, py) inside a box W wide. The
// head is a stadium as wide as the label needs; it stays inside the box — centre clamped
// horizontally, hung below the point when there is no room above — so a label at the crop's edge
// is never cut off or drawn over the overview beside it.
#let pin(px, py, mark) = context {
  let r = 2.8mm
  let h = 2.2 * r // tip to head centre
  let t = text(size: 7pt, weight: "bold", fill: white, mark)
  let hw = calc.max(r, measure(t).width / 2 + 1.2mm)
  let cx = calc.max(hw, calc.min(W - hw, px)) // calc.clamp takes no lengths
  let up = py >= h + r
  let cy = if up { py - h } else { py + h }
  let base = if up { cy + 0.6 * r } else { cy - 0.6 * r } // where the tail leaves the head
  let (x0, y0) = (calc.min(px, cx - 0.8 * r), calc.min(py, base))
  place(top + left, dx: x0, dy: y0, polygon(fill: blue, (cx - 0.8 * r - x0, base - y0), (cx + 0.8 * r - x0, base - y0), (px - x0, py - y0)))
  place(top + left, dx: cx - hw, dy: cy - r, rect(width: 2 * hw, height: 2 * r, radius: r, fill: blue, stroke: 0.7pt + white, align(center + horizon, t)))
}

// The image box clips; the pin is placed in an outer box (it stays inside it, see `pin`).
#let crop(c, mark) = {
  let H = W * c.aspect
  box(width: W, height: H)[
    #place(top + left, box(width: W, height: H, clip: true, stroke: 0.5pt + luma(170), image(c.file, width: W, height: H)))
    #pin(c.pin_x * W, c.pin_y * H, mark)
  ]
}

#let overview(o) = {
  let H = W * o.aspect
  box(width: W, height: H, clip: true, stroke: 0.5pt + luma(170))[
    #place(top + left, image(o.file, width: W, height: H))
    #place(top + left, dx: o.box_x * W, dy: o.box_y * H, rect(width: o.box_w * W, height: o.box_h * H, stroke: 1.2pt + red))
  ]
}

#let missing = box(width: W, height: 30mm, stroke: 0.5pt + luma(170), fill: luma(245))[
  #align(center + horizon)[#text(size: 9pt, fill: luma(110))[#L.no_snapshot]]
]

// Frame + caption, never split; at most W wide and PHOTO_H tall (one cell of a photo row).
#let photo(p) = block(breakable: false)[
  #let w = calc.min(W, PHOTO_H / p.aspect)
  #box(stroke: 1pt + frame, inset: 2pt, image(p.file, width: w - 4pt))
  #v(1mm)
  #text(size: 9pt, style: "italic", fill: luma(80))[#p.caption]
]

// The photos two per row, on the columns of the plan row above (D-029). A row is one unbreakable
// block: its two photos stay side by side on one page, and a row that does not fit moves whole.
// Cells are top-aligned, so a portrait photo beside a landscape one does not stretch it.
#let photo_rows(photos) = for (r, row) in photos.chunks(2).enumerate() {
  if r > 0 { v(4mm) }
  block(width: 100%, breakable: false, grid(
    columns: (W, W),
    column-gutter: GUTTER,
    align: top + left,
    ..row.map(photo),
  ))
}

// ---- the observations, by reference, as a continuous list ----
// Spacing inside the list is explicit (`v`), with the implicit paragraph/block spacing off: the
// ≈ 4.4 mm Typst would add around every piece made the head (header + ID + plan row) ≈ 129 mm,
// just too tall to follow two photos on a page, so every observation took two pages (D-025).
#if data.observations.len() > 0 { pagebreak() }
#[
  #set par(spacing: 0pt)
  #set block(spacing: 0pt)
  #for (k, o) in data.observations.enumerate() [
    #if k > 0 { v(8mm) }
    // Header, ID and plan row on one page together (≈ 104 mm).
    #block(width: 100%, breakable: false)[
      #block(width: 100%, inset: (bottom: 5pt), stroke: (bottom: 0.5pt + luma(150)))[
        #grid(
          columns: (1fr, auto),
          align: (left + bottom, right + bottom),
          column-gutter: 4mm,
          text(size: 14pt)[#data.project.name],
          text(size: 11pt, fill: luma(90))[#o.plan_title],
        )
      ]
      #v(3mm)
      #grid(
        columns: (auto, 1fr),
        align: (left + bottom, right + bottom),
        column-gutter: 4mm,
        [#text(weight: "bold")[#L.id:] #o.ref],
        // An observation a later visit reopened says where it had been closed (D-033).
        if o.reopened != "" { text(size: 9pt, style: "italic", fill: luma(80))[#o.reopened] },
      )
      #v(2mm)
      #rule
      #v(2mm)
      #label(L.plan)
      #v(1.5mm)
      #grid(
        columns: (W, W),
        column-gutter: GUTTER,
        if o.crop != none { crop(o.crop, o.marker) } else { missing },
        if o.overview != none { overview(o.overview) } else { missing },
      )
    ]
    #v(3mm)
    #keep[
      #rule
      #v(2mm)
      #label(L.description)
      #v(1mm)
      #text(hyphenate: true)[#o.description]
    ]
    // The label stays with the first row of photos; without photos (all files missing, or migrated
    // from Sprint 3a) there is none, or it would stick to the next observation.
    #if o.photos.len() > 0 [
      #v(3mm)
      #block(sticky: true)[
        #rule
        #v(2mm)
        #label(L.images)
      ]
      #v(2mm)
      #photo_rows(o.photos)
    ]
  ]
]

// ---- the closed observations (client 2026-10-01 and 2026-12-17, D-032, D-033): all of them since the
// project started, after the open ones, with the plan crop and its labelled pin but no photos and no
// overview. Per entry: the ID and plan title, the crop on the left column, and on the right the
// description and where it was opened and closed; a description taller than the crop goes below
// the crop, at full width. An entry stays on one page up to KEEP_MAX_CLOSED; a taller one may break
// after its header and crop, which stay together ----
#let closed_crop(c) = if c.crop != none { crop(c.crop, c.marker) } else { missing }

#let closed_entry(c) = {
  let head = [
    #rule
    #v(3mm)
    #grid(
      columns: (1fr, auto),
      align: (left + bottom, right + bottom),
      column-gutter: 4mm,
      text(weight: "bold")[#L.id: #c.ref],
      text(size: 10pt, fill: luma(90))[#c.plan_title],
    )
    #v(2mm)
  ]
  let text_of(c) = [
    #text(hyphenate: true)[#c.description]
    #v(2.5mm)
    // Two lines: both together are wider than the column beside the crop.
    #text(size: 9pt, style: "italic", fill: luma(80))[#c.opened #linebreak() #c.closed]
  ]
  layout(size => {
    let side = size.width - W - GUTTER
    let crop_h = if c.crop != none { W * c.crop.aspect } else { 30mm }
    if measure(width: side, text_of(c)).height <= crop_h {
      block(width: 100%, breakable: false)[
        #head
        #grid(columns: (W, 1fr), column-gutter: GUTTER, closed_crop(c), text_of(c))
      ]
    } else {
      block(width: 100%, breakable: true)[
        #block(width: 100%, breakable: false)[#head #closed_crop(c)]
        #v(2.5mm)
        #text_of(c)
      ]
    }
  })
}

#if data.closed.len() > 0 [
  #pagebreak(weak: true)
  #text(size: 14pt, weight: "bold", fill: blue)[#data.closed_title]
  #v(4mm)
  #[
    #set par(spacing: 0pt)
    #set block(spacing: 0pt)
    #for (k, c) in data.closed.enumerate() [
      #if k > 0 { v(5mm) }
      #keep(max: KEEP_MAX_CLOSED, closed_entry(c))
    ]
  ]
]
