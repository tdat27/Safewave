// tom_tat_du_an.typ — Bản tóm tắt trực quan dự án SafeWave (Times New Roman 12.5pt, bố cục 3 trang cân đối)
// Biên dịch độc lập: typst compile --font-path /mnt/c/Windows/Fonts typst/tom_tat_du_an.typ

#import "common.typ": navy, heading-dark, caption-gray, warn-amber, soft-bg, border-inner

// ============================================================================
// 1. CẤU HÌNH NHANH (Phông chữ, cỡ chữ, màu sắc, thông tin chung)
// ============================================================================
#let ui-font = ("Times New Roman", "DejaVu Serif")
#let body-size = 12.5pt

#let hero-bg = rgb("#0B192E")
#let hero-edge = rgb("#38BDF8")
#let hero-mint = rgb("#34D399")
#let kpi-bg = rgb("#F0F7FF")
#let kpi-border = rgb("#BFDBFE")
#let card-line = rgb("#CBD5E1")

#let red-bg = rgb("#FEF2F2")
#let red-border = rgb("#EF4444")
#let red-dark = rgb("#B91C1C")

#let amber-bg = rgb("#FFFBEB")
#let amber-border = rgb("#F59E0B")

#let green-bg = rgb("#ECFDF5")
#let green-border = rgb("#10B981")
#let green-dark = rgb("#047857")

#let project-title = "SafeWave – Hệ thống giám sát an toàn, phát hiện té ngã bằng sóng Wi-Fi"
#let author-name = "Nguyễn Phạm Tuấn Đạt"
#let advisor-name = "Lê Hoàn Chân"

// ============================================================================
// 2. THIẾT LẬP TRANG A4 & PHÔNG TIMES NEW ROMAN 12.5pt
// ============================================================================
#set document(
  title: project-title,
  author: author-name,
)

#set page(
  paper: "a4",
  margin: (x: 1.4cm, top: 1.25cm, bottom: 1.35cm),
  footer: context {
    align(center)[
      #set text(font: ui-font, size: 11pt, fill: caption-gray)
      SafeWave · Bản tóm tắt dự án · Trang #counter(page).display("1 / 1", both: true)
    ]
  },
)

#set text(
  font: ui-font,
  size: body-size,
  lang: "vi",
  region: "vn",
  fill: rgb("#0F172A"),
)

#show raw: set text(font: ui-font, size: 0.96em, weight: "semibold", fill: navy)

#set par(
  justify: true,
  leading: 0.42em,
  spacing: 0.40em,
)

// ============================================================================
// 3. THÀNH PHẦN GIAO DIỆN ĐỒNG ĐỀU CỦA SAFEWAVE
// ============================================================================
#let section-bar(tag, title) = block(above: 0.65em, below: 0.40em, sticky: true, width: 100%)[
  #set par(justify: false)
  #grid(
    columns: (auto, 1fr),
    column-gutter: 8pt,
    align: (left + horizon, left + horizon),
    rect(
      radius: 3pt,
      fill: navy,
      inset: (x: 7pt, y: 3pt),
    )[
      #text(size: 11pt, weight: "bold", fill: white)[#tag]
    ],
    [
      #text(size: 13.5pt, weight: "bold", fill: navy)[#title]
      #v(0.18em)
      #line(length: 100%, stroke: 0.85pt + kpi-border)
    ],
  )
]

#let stat-pill(num, desc, accent: navy) = rect(
  width: 100%,
  height: 100%,
  radius: 5pt,
  fill: kpi-bg,
  stroke: (top: 2.8pt + accent, rest: 0.6pt + kpi-border),
  inset: (x: 6pt, y: 6pt),
)[
  #align(center + horizon)[
    #set par(justify: false, leading: 0.34em, spacing: 0.22em)
    #text(size: 15pt, weight: "bold", fill: accent)[#num] \
    #text(size: 11.5pt, fill: caption-gray)[#desc]
  ]
]

#let contrast-card(title, bg: soft-bg, line-color: card-line, title-color: heading-dark, body) = rect(
  width: 100%,
  height: 100%,
  radius: 5pt,
  fill: bg,
  stroke: (top: 2.8pt + line-color, rest: 0.6pt + line-color),
  inset: (x: 9pt, y: 8pt),
)[
  #set par(justify: false, leading: 0.38em, spacing: 0.26em)
  #text(size: 13pt, weight: "bold", fill: title-color)[#title]
  #v(0.16em)
  #set text(size: body-size, fill: rgb("#1E293B"))
  #body
]

#let visual-panel(img-path, fig-height: 7.2cm, title, note) = rect(
  width: 100%,
  height: 100%,
  radius: 5pt,
  fill: soft-bg,
  stroke: 0.75pt + card-line,
  inset: 7pt,
)[
  #rect(
    width: 100%,
    radius: 3pt,
    fill: white,
    stroke: 0.5pt + rgb("#E2E8F0"),
    inset: 3pt,
  )[
    #align(center)[
      #image(img-path, width: 100%, height: fig-height, fit: "contain")
    ]
  ]
  #v(0.24em)
  #set par(justify: false, leading: 0.36em, spacing: 0.16em)
  #text(size: 12.5pt, weight: "bold", fill: navy)[#title] \
  #text(size: 11.5pt, fill: caption-gray)[#note]
]

#let pipe-step(step-num, name, detail, accent: navy) = rect(
  width: 100%,
  height: 100%,
  radius: 4pt,
  fill: white,
  stroke: (left: 3pt + accent, rest: 0.6pt + card-line),
  inset: (x: 7pt, y: 6pt),
)[
  #align(left + horizon)[
    #set par(justify: false, leading: 0.34em, spacing: 0.16em)
    #text(size: 10.5pt, weight: "bold", fill: accent)[BƯỚC #step-num] \
    #text(size: 12.5pt, weight: "bold", fill: heading-dark)[#name] \
    #text(size: 11.5pt, fill: caption-gray)[#detail]
  ]
]

#let status-pill(label, bg, fg) = box(
  fill: bg,
  stroke: 0.55pt + fg,
  radius: 3pt,
  inset: (x: 5pt, y: 2pt),
)[
  #text(size: 10.5pt, weight: "bold", fill: fg)[#label]
]

// ============================================================================
// TRANG 1: TỔNG QUAN, LÝ DO THỰC HIỆN & NGUYÊN LÝ HOẠT ĐỘNG
// ============================================================================
#rect(
  width: 100%,
  radius: 7pt,
  fill: hero-bg,
  stroke: (left: 4pt + hero-mint),
  inset: (x: 12pt, y: 10pt),
)[
  #grid(
    columns: (1fr, 3.6cm),
    column-gutter: 10pt,
    align: (left + horizon, center + horizon),
    [
      #set par(justify: false, leading: 0.36em, spacing: 0.24em)
      #box(
        fill: rgb("#16345E"),
        stroke: 0.6pt + hero-edge,
        radius: 3pt,
        inset: (x: 6pt, y: 2.5pt),
      )[
        #text(size: 10pt, weight: "bold", fill: hero-edge)[CUỘC THI KHOA HỌC KỸ THUẬT · BẢN TÓM TẮT DỰ ÁN]
      ]
      #v(0.20em)
      #text(size: 16.5pt, weight: "bold", fill: white)[#project-title]
      #v(0.22em)
      #text(size: 12pt, fill: rgb("#CBD5E1"))[
        *Thực hiện:* #author-name #h(0.8em) · #h(0.8em)
        *GVHD:* #advisor-name
      ]
    ],
    [
      #align(center)[
        #image("assets/safewave-logo.png", width: 1.85cm, height: 1.85cm, fit: "contain")
        #v(0.18em)
        #set par(justify: false, leading: 0.28em)
        #text(size: 10pt, weight: "bold", fill: hero-mint)[0 Camera · 0 Thu âm \ 0 Thiết bị đeo]
      ]
    ],
  )
]

#v(0.35em)

// Dải 4 con số nổi bật (4 khung bằng nhau)
#grid(
  columns: (1fr, 1fr, 1fr, 1fr),
  rows: (2.45cm,),
  column-gutter: 7pt,
  stat-pill("842.000 ca", "Tử vong do ngã/năm (WHO)", accent: red-dark),
  stat-pill("3 mạch thu", "Dùng 1 router Wi-Fi sẵn có", accent: navy),
  stat-pill("10 lần/giây", "Đồng bộ trên máy tính", accent: green-dark),
  stat-pill("10/10 lần", "Nhắn Telegram thành công", accent: warn-amber),
)

// Phần 01: Lý do thực hiện & Giải pháp (3 khung bằng nhau)
#section-bar("01", "Lý do thực hiện & Giải pháp của SafeWave")

#grid(
  columns: (1fr, 1fr, 1fr),
  rows: (5.40cm,),
  column-gutter: 7pt,
  contrast-card(
    "Thực tế & Hạn chế hiện có",
    bg: red-bg,
    line-color: red-border,
    title-color: red-dark,
  )[
    • Vũ Thư (Thái Bình) ghi nhận *35,3%* người cao tuổi từng bị ngã. \
    • *Camera* gây ngại riêng tư và mờ khi thiếu sáng. \
    • *Thiết bị đeo* hay quên đeo hoặc quên sạc pin.
  ],
  contrast-card(
    "Khó khăn từ mã tham khảo",
    bg: amber-bg,
    line-color: amber-border,
    title-color: warn-amber,
  )[
    • Thử *1 mạch đơn* dễ báo nhầm khi gõ nhẹ mặt bàn. \
    • Bộ mã gốc có *6 lỗi*: trùng số thứ tự mạch, tự khởi động lại, rớt khi dùng pin, sai mức sóng và vẽ hình người giả.
  ],
  contrast-card(
    "Cách giải quyết của em",
    bg: green-bg,
    line-color: green-border,
    title-color: green-dark,
  )[
    • Lắp *3 mạch thu* cố định, dùng nguồn `5 V` và gửi luân phiên tránh nghẽn. \
    • Ghép sóng nhiều góc, chỉ báo khi *va chạm mạnh kèm nằm yên* và nhắn Telegram.
  ],
)

// Phần 02: Nguyên lý hoạt động 3 bước (ảnh lớn toàn chiều ngang -> chữ trong ảnh cực rõ!)
#section-bar("02", "Nguyên lý hoạt động 3 bước của hệ thống")

#grid(
  columns: (1fr,),
  rows: (11.10cm,),
  visual-panel(
    "assets/sum_nguyen_ly.png",
    fig-height: 9.25cm,
    "Router phát Wi-Fi → 3 mạch thu gửi luân phiên → Máy tính xử lý và báo tin",
    "Dữ liệu sóng được xử lý hoàn toàn tại máy tính ở nhà, không ghi hình và không cần đeo lên người.",
  ),
)

// ============================================================================
// TRANG 2: BỐ TRÍ PHÒNG, QUY TRÌNH 4 BƯỚC & CÁCH PHÁT HIỆN TÉ NGÃ
// ============================================================================
#pagebreak()

// Phần 03: Bố trí tam giác 3 mạch (ảnh lớn toàn chiều ngang)
#section-bar("03", "Cách bố trí 3 mạch và các vùng đứng trong phòng thử nghiệm")

#grid(
  columns: (1fr,),
  rows: (10.45cm,),
  visual-panel(
    "assets/sum_tam_giac.png",
    fig-height: 8.15cm,
    "Bố trí tam giác 3 mạch thu từ một router Wi-Fi và phân chia 3 vùng đứng",
    "Ba mạch đặt cố định ở bàn máy và hai góc sau để thu đa hướng, nhận diện vị trí đứng trong phòng.",
  ),
)

// Phần 04: Quy trình 4 bước (4 hộp bằng nhau)
#section-bar("04", "Quy trình xử lý của hệ thống qua 4 bước")

#grid(
  columns: (1fr, auto, 1fr, auto, 1fr, auto, 1fr),
  rows: (2.85cm,),
  column-gutter: 4pt,
  align: horizon,
  pipe-step("1", "3 mạch thu", "Nghe sóng router, gửi về máy tính", accent: navy),
  text(size: 13pt, weight: "bold", fill: navy)[→],
  pipe-step("2", "Máy tính nhà", "Gom 3 luồng, 10 lần mỗi giây", accent: green-dark),
  text(size: 13pt, weight: "bold", fill: navy)[→],
  pipe-step("3", "Kiểm tra ngã", "Tìm va chạm, nằm yên, lọc đi bộ", accent: warn-amber),
  text(size: 13pt, weight: "bold", fill: navy)[→],
  pipe-step("4", "Cảnh báo xa", "Chờ 10/20/30 giây, nhắn Telegram", accent: red-dark),
)

// Phần 05: Cách phân biệt té ngã 6 bước (ảnh lớn toàn chiều ngang)
#section-bar("05", "Quy trình phát hiện té ngã 6 bước trên máy tính")

#grid(
  columns: (1fr,),
  rows: (10.25cm,),
  visual-panel(
    "assets/sum_trang_thai.png",
    fig-height: 8.20cm,
    "Sơ đồ chuyển trạng thái 6 bước giúp phân biệt té ngã thật với sinh hoạt thường ngày",
    "Chỉ báo khi có va chạm mạnh kèm nằm yên; hủy ngay nếu người vẫn đi bộ đều và tự tắt còi khi đứng dậy.",
  ),
)

// ============================================================================
// TRANG 3: TÍN HIỆU THỰC TẾ, KẾT QUẢ KIỂM TRA & HƯỚNG PHÁT TRIỂN
// ============================================================================
#pagebreak()

// Phần 06: Hai biểu đồ thực nghiệm lớn (đặt cạnh nhau cân đối hoặc xếp dọc rõ nét — xếp 2 ảnh bằng nhau!)
#section-bar("06", "Dữ liệu đo thử thực tế & Nhận diện vùng đứng")

#grid(
  columns: (1fr, 1fr),
  rows: (8.30cm,),
  column-gutter: 8pt,
  visual-panel(
    "assets/sum_tin_hieu.png",
    fig-height: 6.10cm,
    "Tín hiệu đo thử đi bộ và té ngã",
    "Đi bộ không báo nhầm; Lượt ngã 1 báo đúng; Lượt ngã 2 giúp chỉnh lại mức nằm yên.",
  ),
  visual-panel(
    "assets/sum_ket_qua_ml.png",
    fig-height: 6.10cm,
    "Nhận diện có người & 3 vùng đứng",
    "Trên 543 đoạn mẫu: đúng 90,1% có/không người và 70,3% cả 4 vùng đứng.",
  ),
)

// Phần 07: Bảng tổng hợp 3 mục tiêu kiểm tra
#section-bar("07", "Tổng hợp kết quả kiểm tra theo 3 mục tiêu")

#rect(
  width: 100%,
  radius: 5pt,
  fill: white,
  stroke: 0.75pt + card-line,
  inset: 7pt,
)[
  #set par(justify: false, leading: 0.36em, spacing: 0.22em)
  #table(
    columns: (1.05fr, 2.55fr),
    inset: (x: 6pt, y: 5.5pt),
    stroke: 0.5pt + rgb("#E2E8F0"),
    fill: (_, y) => if calc.even(y) { soft-bg } else { white },
    [
      *1. Ghép 3 mạch* \
      #status-pill("Đạt kiểm nhanh", green-bg, green-dark)
    ],
    [
      #set text(size: body-size)
      3 mạch giữ đúng số thứ tự, chạy ổn định ở lượt thử 20 giây/mạch; gửi *10/10* tin Telegram (≈ 1,1 giây); đạt *235/235* bài kiểm tra phần mềm. *Cần đo liên tục 12–24 giờ.*
    ],
    [
      *2. So 3 vs 1 mạch* \
      #status-pill("Cần đo thêm", amber-bg, warn-amber)
    ],
    [
      #set text(size: body-size)
      Chưa đủ dữ liệu đối chứng để kết luận 3 mạch giảm bao nhiêu phần trăm báo nhầm. Một số lượt ngã mới thu gần đây còn bị bỏ sót khi chạy thử lại.
    ],
    [
      *3. Đoán vùng phòng* \
      #status-pill("Khả quan", kpi-bg, navy)
    ],
    [
      #set text(size: body-size)
      Trên *543 đoạn mẫu*, phần mềm nhận biết đúng *90,1%* lúc có/không người và *70,3%* 4 vùng đứng trong tích tắc (≈ 14,8 µs). Hiện chỉ hiển thị phụ trợ.
    ],
  )
]

// Phần 08: Hai cột bằng nhau cuối trang — Ưu điểm & Hạn chế hiện tại
#section-bar("08", "Tổng kết kết quả & Hướng phát triển tiếp theo")

#grid(
  columns: (1fr, 1fr),
  rows: (6.45cm,),
  column-gutter: 8pt,
  contrast-card(
    "Ưu điểm nổi bật của hệ thống",
    bg: green-bg,
    line-color: green-border,
    title-color: green-dark,
  )[
    • *Giữ kín riêng tư:* Không dùng camera hay micro; toàn bộ dữ liệu giữ tại máy tính ở nhà. \
    • *Tiện cho người cao tuổi:* Không cần đeo lên người hay sạc pin; tận dụng Wi-Fi sẵn có. \
    • *Cảnh báo hai chiều:* Bấm *"Đã kiểm tra"* trên Telegram để tắt còi, hoặc *"Báo nhầm"* để giảm nhạy. \
    • *Mở để kiểm chứng:* Mã nguồn công khai để cộng đồng cùng thử nghiệm và góp ý.
  ],
  contrast-card(
    "Hạn chế hiện tại & Kế hoạch làm tiếp",
    bg: amber-bg,
    line-color: amber-border,
    title-color: warn-amber,
  )[
    • *Tốc độ thu còn chậm:* Mỗi mạch thu khoảng 6 gói/giây nên dựa chính vào lúc nằm yên. \
    • *Chỉnh lại bộ lọc ngã:* Xem vì sao một số lượt ngã mới bị bỏ sót để tinh chỉnh ngưỡng. \
    • *Thử nghiệm dài ngày:* Chạy liên tục 12–24 giờ, gõ bàn 20 lần (1 vs 3 mạch) và ghi ≥ 30 lượt ngã có đệm. \
    • *Giới hạn:* Chỉ hỗ trợ cảnh báo sớm, không thay thế thiết bị y tế hay người chăm sóc.
  ],
)
