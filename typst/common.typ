// common.typ — Tiện ích định dạng dùng chung cho báo cáo SafeWave

#let navy = rgb("#1E3A8A")
#let heading-dark = rgb("#0F172A")
#let toc-sub = rgb("#1E293B")
#let caption-gray = rgb("#334155")
#let warn-amber = rgb("#B45309")
#let soft-bg = rgb("#F8FAFC")
#let border-outer = rgb("#334155")
#let border-inner = rgb("#94A3B8")

// Đoạn văn chuẩn thụt đầu dòng 1 cm
#let ipar(body) = par(justify: true)[#h(1cm)#body]

// Mục liệt kê hoặc đánh số có thụt treo
#let hang-item(body) = pad(left: 0.25cm)[
  #par(justify: true, hanging-indent: 0.45cm)[#body]
]

// Đoạn chú thích / nhận xét dưới bảng hoặc tiểu mục (không thụt đầu dòng)
#let note-par(size: 12pt, body) = par(justify: true)[
  #set text(size: size, style: "italic", fill: black)
  #body
]

// Ghi chú vị trí dự kiến ảnh chụp thực tế
#let placeholder-note(body) = align(center)[
  #set par(justify: false)
  #set text(size: 11.5pt, style: "italic", fill: warn-amber)
  #body
]

// Mục tài liệu tham khảo có thụt treo 0.7 cm
#let ref-item(body) = par(justify: false, hanging-indent: 0.7cm)[
  #set text(size: 9.2pt, fill: black)
  #set par(leading: 0.16em, spacing: 0.05em)
  #body
]

// Khối giữ từng mục tài liệu tham khảo không bị ngắt trang giữa dòng
#let bib-block(body) = block(breakable: false, above: 0pt, below: 0.07em)[#body]

// Liên kết nội bộ tới danh mục tài liệu tham khảo (<ref-N> đặt tĩnh trong 05_tai_lieu_tham_khao.typ)
#let cref(n) = link(label("ref-" + str(n)))[#str(n)]
#let cite1(n) = [[#cref(n)]]
#let cite-n(..nums) = [[#nums.pos().map(n => cref(n)).join([, ])]]
#let cite-sec(n, note) = [[#cref(n), #note]]

// Khối hình ảnh kèm chú thích bên dưới
#let sw-fig(img, caption) = block(
  above: 0.18em,
  below: 0.18em,
  breakable: false,
  width: 100%,
)[
  #align(center)[
    #img
    #v(0.12em)
    #set par(justify: false, leading: 0.32em)
    #text(size: 10.5pt, style: "italic", fill: caption-gray)[#caption]
  ]
]

// Bảng dữ liệu chuẩn SafeWave: tiêu đề #1E3A8A phía trên, header lặp khi qua trang
#let sw-tbl(
  title: none,
  columns: auto,
  text-size: 10.5pt,
  headers: (),
  rows: (),
) = {
  let ncols = headers.len()
  let nrows = rows.len() + 1
  if title != none {
    block(above: 0.28em, below: 0.16em, sticky: true, width: 100%)[
      #align(center)[
        #set par(justify: false, leading: 0.32em)
        #text(size: 11pt, weight: "bold", fill: navy)[#title]
      ]
    ]
  }
  block(
    above: if title != none { 0pt } else { 0.20em },
    below: 0.22em,
    breakable: true,
    width: 100%,
  )[
    #set par(justify: false, leading: 0.28em, spacing: 0.14em)
    #set text(size: text-size, fill: black)
    #show table.cell.where(x: 0): set text(weight: "bold")
    #show table.cell.where(y: 0): set text(fill: white, weight: "bold")
    #show table.cell: set block(breakable: false)
    #table(
      columns: columns,
      inset: (x: 3.2pt, y: 2.0pt),
      align: (_, y) => if y == 0 { center + horizon } else { left + horizon },
      fill: (_, y) => if y == 0 { navy } else if calc.odd(y) { white } else { soft-bg },
      stroke: (x, y) => (
        top: if y == 0 { 0.75pt + border-outer } else { 0.5pt + border-inner },
        bottom: if y == nrows - 1 { 0.75pt + border-outer } else { 0.5pt + border-inner },
        left: if x == 0 { 0.75pt + border-outer } else { 0.5pt + border-inner },
        right: if x == ncols - 1 { 0.75pt + border-outer } else { 0.5pt + border-inner },
      ),
      table.header(..headers),
      ..rows.fold((), (acc, r) => acc + r),
    )
  ]
}
