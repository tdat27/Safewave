#import "../common.typ": sw-tbl

#pagebreak()
#heading(level: 1, numbering: none, outlined: true)[PHỤ LỤC]

#heading(level: 2, numbering: none, outlined: false)[Phụ lục A. Giải thích thuật ngữ và đơn vị chuẩn trong báo cáo]

#sw-tbl(
  columns: (5.03fr, 10.97fr),
  text-size: 11pt,
  headers: (
    [Thuật ngữ / Đơn vị],
    [Ý nghĩa và cách hiểu chuẩn],
  ),
  rows: (
    (
      [CSI (Channel State Information)],
      [Thông tin trạng thái kênh truyền mô tả biên độ (độ mạnh) và độ lệch pha của các làn sóng phụ giữa bộ phát Wi-Fi và bo thu.],
    ),
    (
      [Khung beacon, UDP, Địa chỉ MAC],
      [Beacon là khung quảng bá định kỳ giúp nhận biết router; UDP là giao thức truyền gói tin nhanh trong mạng nội bộ; Địa chỉ MAC là mã phần cứng duy nhất gắn cho mỗi router/card mạng.],
    ),
    (
      [Độ nhạy (Sensitivity) & Độ đặc hiệu (Specificity)],
      [Độ nhạy là tỷ lệ các ca ngã thật được hệ thống bắt đúng (càng cao càng ít bỏ sót ngã); Độ đặc hiệu là tỷ lệ thời gian hoặc hoạt động bình thường không bị báo động giả (càng cao càng ít báo nhầm).],
    ),
    (
      [Hệ số ngưỡng (sensitivity\_scale)],
      [Hệ số nhân ngưỡng va chạm trên máy chủ (mặc định 1,00x; giá trị sau tune `fall-tuner` là 1,029x; mỗi lần bấm 'Báo nhầm' tăng ×1,04 tới trần 1,12x — tăng hệ số này làm ngưỡng cao hơn, tức bộ dò bớt nhạy đi để giảm báo nhầm).],
    ),
    (
      [Báo động giả],
      [Trạng thái hệ thống bật cảnh báo NGHI NGỜ TÉ NGÃ trong khi người thực tế chỉ đi đứng, ngồi hoặc chạm nhẹ đồ đạc.],
    ),
    (
      [Pha nằm yên],
      [Khoảng thời gian người nằm bất động trên sàn ngay sau cú va chạm; là bước lọc phân biệt cú ngã với người vẫn đi tiếp.],
    ),
    (
      [Lượt thử & Đoạn mẫu],
      [Lượt thử là 1 phiên quay kịch bản liên tục (ngã/đi bộ); đoạn mẫu là một cửa sổ cắt dài 2 giây (20 bước × 3 bo × 64 làn sóng) dùng cho Random Forest.],
    ),
    (
      [TDM & TSF],
      [TDM là vòng gửi UDP theo khe thời gian luân phiên (25 ms/bo, chu kỳ 75 ms) bám đồng hồ chuẩn TSF của router để 3 bo không gửi đè lên nhau.],
    ),
    (
      [RTI (16×16) & NVS],
      [RTI là phép nội suy độ mờ vô tuyến 2D minh họa thô quanh 3 bo; NVS là vùng nhớ bền vững trên ESP32-S3 giữ tên Wi-Fi và mã bo 1–3 khi mất điện.],
    ),
    (
      [Watchdog & ENOMEM],
      [Watchdog tự khởi động lại mạch nếu vòng lặp không nghỉ; ENOMEM là lỗi tràn bộ nhớ hàng đợi gửi gói mạng trên mạch.],
    ),
    (
      [RSSI, AGC, Hampel, EMA],
      [RSSI đo độ mạnh sóng thu; AGC/Hampel/EMA là ba tầng lọc nhảy vọt khuếch đại chip, gai nhiễu đột biến và làm mượt chuỗi biến động theo thời gian.],
    ),
    (
      [Đơn vị: Hz, µs, dBm, rad],
      [Hz: số nhịp/gói mỗi giây; µs: phần triệu giây (1 ms = 1.000 µs); dBm: mức công suất sóng theo thang logarit âm (càng gần 0 càng mạnh); rad: radian đo độ lệch pha sóng.],
    ),
    (
      [Ghi chú nhịp sinh tồn],
      [Tầng lọc dải tần thấp (thở 0,1–0,5 Hz; tim 0,8–2,0 Hz) mới là thử nghiệm phần mềm (`vital_signs.rs`, 18 kiểm thử đơn vị), chưa kiểm chứng đối chiếu máy SpO2 chuẩn.],
    ),
  ),
)

