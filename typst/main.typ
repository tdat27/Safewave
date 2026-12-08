// main.typ — Báo cáo nghiên cứu khoa học kỹ thuật SafeWave
// Khổ A4, Times New Roman 14pt, cách dòng đơn, lề trái 3cm, phải/trên/dưới 2cm

#import "common.typ": navy, heading-dark, toc-sub

#set document(
  title: "SafeWave – Hệ thống giám sát an toàn, phát hiện té ngã bằng sóng Wi-Fi",
  author: "Nguyễn Phạm Tuấn Đạt",
)

#set page(
  paper: "a4",
  margin: (left: 3cm, right: 2cm, top: 2cm, bottom: 2cm),
  footer: context {
    let pg = counter(page).get().first()
    if pg > 1 {
      align(center)[
        #set text(size: 12pt, fill: black)
        #counter(page).display()
      ]
    }
  },
)

#set text(
  font: ("Times New Roman", "DejaVu Serif"),
  size: 14pt,
  lang: "vi",
  region: "vn",
  fill: black,
)

#show raw: set text(style: "normal", weight: "regular", size: 0.88em)

#set par(
  justify: true,
  leading: 0.38em,
  spacing: 0.24em,
)

#set table(align: left + horizon)

#set heading(numbering: (..nums) => {
  let arr = nums.pos()
  if arr.len() == 1 {
    numbering("I.", arr.at(0))
  } else if arr.len() == 2 {
    str(arr.at(0)) + "." + str(arr.at(1)) + "."
  }
})

#show heading.where(level: 1): it => block(above: 0.45em, below: 0.20em, sticky: true)[
  #set par(justify: false, leading: 0.36em)
  #set text(size: 14pt, weight: "bold", fill: navy)
  #it
]

#show heading.where(level: 2): it => block(above: 0.35em, below: 0.16em, sticky: true)[
  #set par(justify: false, leading: 0.36em)
  #set text(size: 14pt, weight: "bold", fill: heading-dark)
  #it
]

// ============================================================================
// TRANG 1: TRANG BÌA
// ============================================================================
#page(
  header: none,
  footer: none,
  background: pad(
    top: 1.3cm,
    bottom: 1.3cm,
    left: 2.1cm,
    right: 1.1cm,
    align(center + horizon)[
      #image("assets/cover_border.png", width: auto, height: 100%)
    ],
  ),
)[
  #set text(size: 14pt)
  #v(1.8em)
  #align(center)[
    #set par(justify: false, leading: 0.42em)
    #text(size: 16pt, weight: "bold", fill: navy)[BÁO CÁO NGHIÊN CỨU KHOA HỌC KỸ THUẬT]
    #v(12pt)
    #text(size: 14pt, fill: black)[*Lĩnh vực dự thi:* Hệ thống nhúng]
    #v(0.7fr)
    #text(size: 14pt, weight: "bold", fill: navy)[TÊN DỰ ÁN:]
    #v(6pt)
    #text(size: 16pt, weight: "bold", fill: heading-dark)[
      SafeWave – Hệ thống giám sát an toàn, \
      phát hiện té ngã bằng sóng Wi-Fi
    ]
  ]
  #v(0.45fr)
  #par(justify: true, leading: 0.42em)[
    *Nội dung cơ bản của dự án:* Xây dựng nguyên mẫu gồm ba bo mạch thu sóng Wi-Fi thụ động từ một bộ phát trong phòng, hướng tới theo dõi an toàn không cần camera hay thiết bị đeo. Máy tính cục bộ phân tích biến động sóng theo nhiều bước và gửi cảnh báo hai chiều qua Telegram.
  ]
  #v(0.55fr)
  #pad(left: 2.1cm)[
    #set par(justify: false, leading: 0.50em, spacing: 0.42em)
    *Người thực hiện:* Nguyễn Phạm Tuấn Đạt \
    *Giáo viên hướng dẫn:* Lê Hoàn Chân
  ]
  #v(1fr)
  #align(center)[
    #set par(justify: false)
    *Năm thực hiện:* 2026
  ]
  #v(1.2em)
]

// ============================================================================
// TRANG 2: MỤC LỤC
// ============================================================================
#align(center)[
  #text(size: 14pt, weight: "bold", fill: navy)[MỤC LỤC]
]
#v(0.3em)
#show outline.entry.where(level: 1): set text(size: 13pt, weight: "bold", fill: heading-dark)
#show outline.entry.where(level: 2): set text(size: 12.5pt, weight: "regular", fill: toc-sub)
#outline(title: none, depth: 2, indent: 1.2em)

// ============================================================================
// NỘI DUNG CHÍNH
// ============================================================================
#include "chapters/00_tom_tat.typ"
#include "chapters/01_li_do_chon_du_an.typ"
#include "chapters/02_van_de_va_gia_thuyet.typ"
#include "chapters/03_thiet_ke_phuong_phap.typ"
#include "chapters/04_tien_hanh_ket_qua.typ"
#include "chapters/05_tai_lieu_tham_khao.typ"
