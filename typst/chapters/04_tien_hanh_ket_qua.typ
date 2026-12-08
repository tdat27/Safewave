#import "../common.typ": *

= TIẾN HÀNH NGHIÊN CỨU

== Quá trình thực hiện và những điểm ngoặt

#ipar[Từ tháng 9 đến đầu tháng 12/2026, quá trình nghiên cứu trải qua ba chặng gắn với các vấn đề thực tế trên 3 mạch ESP32-S3:]

#ipar[Ở chặng đầu từ 10/09 đến 02/10, khi rà soát bộ khung tham khảo #cite1(6), tôi phát hiện 6 lỗi nền tảng như liệt kê ở Bảng 4.4. Khi thử trên 1 bo đơn lẻ, tôi ghi nhận một quan sát định tính ban đầu là vô tình gõ nhẹ mặt bàn đặt bo cũng làm tín hiệu rung giống cú ngã; do chưa đo lặp 20 lần đối chứng giữa 1 bo và 3 bo, hướng chuyển sang ghép ba bo được chọn để kiểm chứng ở chặng sau. Sang giai đoạn dựng hệ ba mạch từ 03/10 đến 28/11, sau khi tách mã NVS và đặt nhịp nghỉ nhân CPU phụ, ba bo vẫn rớt ngẫu nhiên khi cấp bằng pin. Qua phép hoán đổi chéo hai cục pin của Mạch 1 và Mạch 3, lỗi chạy theo một cục pin, nghi do sụt áp lúc chip Wi-Fi phát sóng dù chưa đo dòng áp trực tiếp. Cả ba bo được chuyển sang nguồn 5 V cố định và không ghi nhận tự khởi động lại trong kiểm tra nhanh 20 s mỗi bo.]

#ipar[Ở chặng cuối từ 29/11 đến 08/12, tôi ghi 4 lượt thử trên bản phần mềm ngày 29/11. Ở lần đo đầu này, Lượt ngã 2 bị bỏ sót do hệ thống hủy đi bộ sớm ở mốc 6,71 s sau khi vào theo dõi lúc 5,85 s, còn lượt đi bộ 2 người bắt đầu ghi khi cảnh báo đã bật sẵn từ khoảng 4,6 s trước. Sau đó, tôi đưa đoạn sóng Lượt ngã 2 vào bộ kiểm thử hồi quy, nâng thời gian xác nhận nằm yên lên ≥ 1,55 s cho đa mạch và ≥ 1,65 s cho 1 bo, bổ sung hai tầng hủy đi bộ ở 0,80 s toàn phòng và 1,60–1,90 s từng bo, đồng thời chỉnh mức tăng ngưỡng +4% đến trần 1,12x khi bấm nút 'Báo nhầm'. Đến ngày 08/12, ở mốc phát hành `safewave-v1.0`, tôi thu mới 234 đoạn 1 người gộp với 99 đoạn phòng trống từ 30/11 thành 333 đoạn học máy, đồng thời chạy `fall-tuner` quét 1.322 ứng viên để kiểm thử hồi quy trên 4 tệp 29/11. Ngay sau mốc nhãn này trong cùng ngày 08/12, bộ dữ liệu trên đĩa được mở rộng tiếp lên 543 đoạn học máy và bổ sung 3 tệp ghi ngã mới có lưu khung CSI thô để tái đánh giá bằng `fall-tuner`.]

== Kết quả đo đạc và phân tích

#par(justify: true)[#text(size: 12pt)[#text(fill: navy)[*Quy ước chung:*] Một *lượt thử* là một phiên quay kịch bản; một *bản ghi máy chủ* là một dòng dữ liệu trên PC, đạt 28,2–29,8 dòng/s ở bản 29/11 và chuẩn 10 Hz từ 30/11; một *đoạn mẫu 2 s* là cửa sổ học máy trượt mỗi 0,3 s. Vì chưa có video hay nút đánh dấu độc lập để xác định thời điểm chạm sàn thật, báo cáo chỉ ghi mốc chuyển trạng thái trong tệp và không tính độ trễ phát hiện ngã. Trong Hình 4.3, đường đứt đỏ là điểm nghi ngờ tổng hợp từ 0 đến 1, với mức 0,72 tương ứng 72% lúc bật cảnh báo ở Lượt 1.]]

#sw-tbl(
  title: [Bảng 4.1. Khảo sát sơ bộ bản cũ (29/11) và kiểm thử hồi quy `fall-tuner` mốc `safewave-v1.0` trên 4 tệp chỉnh ngưỡng],
  columns: (2.7fr, 4.4fr, 4.7fr, 4.2fr),
  text-size: 9.8pt,
  headers: (
    [Tình huống (Thời lượng)],
    [Khảo sát live 29/11 (bản cũ)],
    [Hồi quy `fall-tuner` 08/12],
    [Ghi nhận mốc và vai trò dữ liệu],
  ),
  rows: (
    (
      [Ngã thử Lượt 1 (17,6 s)],
      [Ngưỡng 1,1025x: vào theo dõi lúc 4,88 s; bật cảnh báo ở 6,00 s.],
      [Bật cảnh báo trong tệp ở mốc 6,40 s.],
      [Thiếu video độc lập nên chưa đo độ trễ thực; tệp phát triển.],
    ),
    (
      [Ngã thử Lượt 2 (11,4 s)],
      [Ngưỡng 1,05x: vào theo dõi lúc 5,85 s; tắt ở 6,71 s nên bỏ sót.],
      [Bật cảnh báo trong tệp ở mốc 7,10 s.],
      [Đã dùng để chỉnh ngưỡng nằm yên; đưa vào tập hồi quy, không tính độ nhạy.],
    ),
    (
      [Đi bộ 1 người (19,1 s)],
      [Ngưỡng 1,2544x: 0/1 lượt báo giả trên 545 dòng ghi.],
      [0/1 báo giả từ đầu lượt.],
      [Không có ngã; tệp đối chứng hồi quy.],
    ),
    (
      [Đi bộ 2 người (15,1 s)],
      [Ngưỡng 1,22x: cảnh báo bật sẵn từ ≈ 4,6 s trước khi ghi.],
      [0/1 báo giả từ trạng thái nghỉ.],
      [Đã dùng chỉnh bước nút 'Báo nhầm'; không tính độ đặc hiệu.],
    ),
  ),
)

#note-par(size: 11pt)[Nhận xét Bảng 4.1: Kết quả phát lại trên `fall-tuner` chỉ là kiểm thử hồi quy trên chính 4 tệp đã dùng để chỉnh ngưỡng trong chế độ thiếu mảng pha gốc, không phải số đo độ nhạy hay độ đặc hiệu độc lập. Báo cáo không tính độ trễ phát hiện ngã vì thiếu mốc va chạm từ video, và loại bỏ đối chiếu bộ dò bo lẻ cũ vốn đếm theo từng gói do khác thuật toán lẫn đơn vị đo.]

#sw-fig(
  image("../assets/fig_4_1_tom_tat_chi_so.png", width: 82%),
  [Hình 4.1. Tổng hợp nghiệm thu Câu hỏi 1 (20 s/bo), khảo sát – hồi quy bộ dò mốc `safewave-v1.0` (29/11–08/12) và giới hạn Câu hỏi 2.],
)

#sw-tbl(
  title: [Bảng 4.2. Kết quả phần cứng, đường truyền, giao diện, Telegram và kiểm thử Rust],
  columns: (4.0fr, 3.6fr, 8.4fr),
  text-size: 9.8pt,
  headers: (
    [Hạng mục kiểm tra],
    [Quy mô thử],
    [Kết quả ghi nhận và giới hạn],
  ),
  rows: (
    (
      [Vận hành 3 bo (kiểm nhanh 20 s)],
      [3 bo × 20 s nối tiếp],
      [Giữ đúng mã 1–3; không ghi nhận tự khởi động lại trong 3 lượt chạy nối tiếp 20 s mỗi bo trên nguồn 5 V.],
    ),
    (
      [Tốc độ, đồng bộ và giữ mẫu 10 Hz],
      [4 tệp 29/11 (63,22 s); 10 phiên ML],
      [Bản 29/11 đạt M1: 6,08–6,48; M2: 6,06–6,48; M3: 6,02–6,66 gói/s, thấp hơn 50,1%–54,8% so với trần TDM 13,33 gói/s. Lệch giờ cập bến PC giữa 3 bo trung vị 100–111 ms, p95 đạt 103–117 ms; 10 phiên học máy chỉ lưu tỷ lệ đồng bộ 50%–100%, trung vị 100%.],
    ),
    (
      [Dòng mẫu học máy mốc `v1.0`],
      [309 → 99 + 234 = 333],
      [Đợt 30/11 thu 309 đoạn, loại 29 đoạn hụt gói dưới 50% để giữ 280 đoạn. Sang 08/12, mốc `v1.0` giữ 99 đoạn trống từ 30/11 (65 học, 34 kiểm) và thu mới 234 đoạn 1 người (132 học, 102 kiểm), đạt 333 đoạn.],
    ),
    (
      [RSSI, hiệu chuẩn và giao diện],
      [3 bo thật; 520 px PC],
      [RSSI hết kẹt 0 dBm, dao động trong khoảng −31 đến −51 dBm; lưu đủ nền phòng và 3 điểm neo; hết tràn khung ở 520 px máy tính, chưa thử màn hình 320 px.],
    ),
    (
      [Telegram và kiểm thử Rust],
      [10 tin thật và `cargo test`],
      [10/10 tin Telegram gửi thành công, khâu mạng mất ≈ 1,1 s trong khoảng 0,86–1,69 s sau đếm ngược. Đạt 235/235 kiểm thử đơn vị Rust gồm 62 bài do tôi chỉ đạo, AI hỗ trợ sinh và 173 bài kế thừa từ RuView, trong đó có 29 bài nhịp sinh tồn với 18 bài giả lập và 144 bài quét Wi-Fi.],
    ),
  ),
)

#note-par(size: 10.8pt)[Diễn giải thông số đồng bộ ở Bảng 4.2: Mức chênh lệch 50,1%–54,8% là khoảng cách giữa tốc độ thu thực 6,02–6,66 gói/s với trần lập lịch TDM 13,33 gói/s, nghi do phách nhịp chu kỳ đọc, chưa phải tỷ lệ mất gói theo chuỗi số thứ tự. Độ lệch 100–111 ms đo hiệu thời điểm gói mới nhất cập bến PC giữa 3 bo; vì mỗi bo gửi tuần tự cách nhau khoảng 50 ms trên chu kỳ gói 150–164 ms, độ lệch này phản ánh độ trễ cập bến thực tế, đủ nhỏ so với pha nằm yên ≥ 1,55 s nhưng thô hơn xung va chạm ngắn.]

#sw-tbl(
  title: [Bảng 4.3. Kết quả Random Forest mốc `safewave-v1.0` trên 4 phiên tách (1 phiên mỗi lớp, 08/12/2026)],
  columns: (3.6fr, 3.0fr, 1.9fr, 2.0fr, 5.5fr),
  text-size: 9.8pt,
  headers: (
    [Nhiệm vụ ngữ cảnh],
    [Số phiên và đoạn độc lập],
    [Cửa sổ đạt],
    [Chính xác],
    [Phân bố và phạm vi dữ liệu],
  ),
  rows: (
    (
      [Có / không có người],
      [4 phiên tách, ≈ 20 đoạn độc lập],
      [136 / 136],
      [100,0%],
      [Trống: 1 phiên 30/11; 1 người: 3 phiên 08/12; Macro-F1 = 1,000, có nguy cơ lẫn trôi nền khác ngày.],
    ),
    (
      [3 vùng đứng + lớp trống],
      [4 phiên tách, ≈ 20 đoạn độc lập],
      [130 / 136],
      [95,6%],
      [Mỗi lớp 1 phiên: trống 34/34; bàn 34/34; giữa 34/34; sau 28/34 với 6 nhầm bàn; Macro-F1 = 0,956.],
    ),
    (
      [Tốc độ xử lý cửa sổ],
      [4 phiên và 5.000 lượt Rust],
      [< 0,04 ms],
      [15,2 µs / ≈ 23,2 µs],
      [15,2 µs suy luận 2 mô hình; ≈ 23,2 µs gồm trích 40 đặc trưng và suy luận, p95 đạt 35,7 µs.],
    ),
  ),
)

#note-par(size: 11pt)[Nhận xét Bảng 4.3: Kết quả ở mốc `safewave-v1.0` chưa đủ chứng cứ trả lời Câu hỏi 3 vì lớp trống thu ngày 30/11 khác ngày với 3 lớp có người thu ngày 08/12 nên mô hình dễ học theo sự trôi nền giữa hai ngày; mỗi phiên 10 s trượt 0,3 s chồng lấp 85% khiến 136 cửa sổ chỉ tương đương khoảng 20 đoạn độc lập; ngoài ra dữ liệu còn có lọc đồng bộ ≥ 50% và mô hình chưa nối vào bộ dò ngã.]

#ipar[*Cập nhật dữ liệu mở rộng sau mốc `safewave-v1.0` trên đĩa:* Ngay sau mốc nhãn `safewave-v1.0` vào tối 08/12, kho dữ liệu thực tế trên đĩa được bổ sung thêm phiên đo mới. Ở nhánh học máy, sau một mốc trung gian đạt 430 đoạn với độ chính xác 4 vùng 97,6% được nhắc trong tệp tóm tắt dự án riêng, tập dữ liệu hiện tại đã mở rộng lên *543 đoạn thuộc 17 phiên*, gồm 311 đoạn huấn luyện và 232 đoạn kiểm tra tách phiên nhờ thêm các phiên 1 người ở khu bàn máy và khu phía sau. Trên tập kiểm tra 232 đoạn này, độ chính xác phân biệt có/không người giảm xuống còn *90,1%*, tức 209/232 đoạn với Macro-F1 `0,865` do 23 đoạn trống bị nhận nhầm thành 1 người; độ chính xác 4 lớp giảm còn *70,3%*, tức 163/232 đoạn với Macro-F1 `0,714` do 40 đoạn khu phía sau bị nhầm sang khu bàn máy và 28 đoạn trống bị phân tán sang các vùng có người, trong khi tốc độ suy luận trung bình đạt *14,8 µs*. Diễn biến này khẳng định rõ hơn rằng Câu hỏi 3 vẫn thiếu dữ liệu kiểm chứng khác ngày và cân bằng vùng. Song song đó, hệ thống cũng ghi mới 3 tệp ngã ngày 08/12 có lưu đầy đủ khung CSI thô gồm 560, 710 và 328 khung `raw_csi_frame` trong các tệp `.jsonl`. Khi chạy lại `fall-tuner` theo tỷ lệ *6 phiên huấn luyện / 1 phiên kiểm tra* trên *1.382 ứng viên*, độ nhạy đạt *50%* trên tập huấn luyện, tương ứng 2/4 ca ngã với độ trễ báo trung bình rút từ 5,3 s xuống 3,9 s và không báo nhầm, còn tập kiểm tra đạt *0%* với 0/1 ca ngã; riêng tệp mục lục `fall_manifest.json` hiện vẫn giữ bản ghi tạm chưa cập nhật (`has_raw_csi: false`, `0` khung) cho 3 tệp mới này và cần làm mới đồng bộ.]

#sw-fig(
  image("../assets/fig_4_2_ket_qua_ml.png", width: 82%),
  [Hình 4.2. Dòng dữ liệu mốc `safewave-v1.0` gồm 333 đoạn (99 trống 30/11 + 234 có người 08/12) và kết quả trên 4 phiên tách.],
)

#sw-fig(
  image("../assets/fig_4_3_tin_hieu_that.png", width: 75%),
  [Hình 4.3. Dao động chuẩn hóa ở trục trái và điểm nghi ngờ tổng hợp 0–1 ở trục phải (mức 0,72 = 72%) trên 3 tệp bản 29/11.],
)

#placeholder-note[\[Vị trí dự kiến ảnh chụp màn hình giao diện theo dõi trực tiếp SafeWave cùng 3 mạch.\]]

#sw-tbl(
  title: [Bảng 4.4. Sáu sự cố kỹ thuật nền tảng và phạm vi kiểm tra nhanh trên nguyên mẫu],
  columns: (4.3fr, 5.2fr, 6.5fr),
  text-size: 9.8pt,
  headers: (
    [Sự cố gặp phải],
    [Nguyên nhân tìm thấy],
    [Cách xử lý và phạm vi kiểm chứng],
  ),
  rows: (
    (
      [1. Ba bo gửi trùng mã 1],
      [Mã số 1 gắn cứng ở phần đóng gói tin.],
      [Đọc mã 1–3 động từ bộ nhớ NVS; giữ đúng mã sau khởi động lại.],
    ),
    (
      [2. Bo tự khởi động lại],
      [Vòng lặp nhân CPU phụ thiếu nhịp nghỉ.],
      [Đặt tối thiểu 1 nhịp nghỉ; 0 lần tự khởi động lại trong 20 s kiểm tra mỗi bo.],
    ),
    (
      [3. Tràn bộ nhớ gửi và rớt mạch],
      [Gửi quá nhanh khi đón sóng; lỗi rớt mạch chạy theo một cục pin khi đổi chéo.],
      [Chia khe UDP 25 ms/bo cùng nguồn 5 V; 0 lần rớt mạch trong 20 s kiểm tra mỗi bo.],
    ),
    (
      [4. RSSI kẹt ở 0 dBm],
      [Máy chủ đọc lệch vị trí byte chỉ số sóng.],
      [Sửa đọc đúng byte 16, hết kẹt 0 dBm, đo được −31 đến −51 dBm.],
    ),
    (
      [5. Giao diện hiện 3/3 và tràn hẹp],
      [Thiếu kiểm mất tín hiệu 10 s và CSS rộng cố định.],
      [Chỉ đếm bo có gói trong 10 s; hết tràn ở 520 px máy tính, chưa thử 320 px.],
    ),
    (
      [6. Vẽ khung xương người giả],
      [Bộ xử lý cũ phỏng đoán khung xương ảo.],
      [Bỏ vẽ khung xương giả, chỉ hiện trạng thái có người hoặc vùng đứng ngữ cảnh.],
    ),
  ),
)

#v(0.35em)
#par(justify: true)[#text(fill: heading-dark)[*Cơ chế tránh báo giả của mốc xác nhận 1,55 s:*] Dù ngưỡng xóa vết đi bộ riêng trên từng bo là 1,60–1,90 s lớn hơn mốc xác nhận 1,55 s, người đang đi bộ không chạm tới báo ngã nhờ ba lớp chắn liên tiếp: thứ nhất là lớp khiên nhận diện nhịp đi bộ sau 7–8 nhịp chuyển động trước va chạm; thứ hai là tầng hủy toàn phòng sớm từ mốc 0,80 s nếu xuất hiện 5 nhịp bước liên tiếp khoảng 0,5 s, giúp hủy theo dõi ngay quanh 1,2–1,3 s; thứ ba là điều kiện cả phòng phải yên ắng với tối thiểu 6 nhịp tĩnh tại mốc ≥ 1,55 s. Ngưỡng 1,60–1,90 s chỉ đóng vai trò lớp dọn muộn nhằm tránh hủy nhầm người ngã thật khi biên độ tụt chậm như Lượt ngã 2.]

== Hạn chế hiện tại và kế hoạch khắc phục

#sw-tbl(
  title: [Bảng 4.5. Tổng hợp hạn chế theo thứ tự ưu tiên, ảnh hưởng và kế hoạch khắc phục],
  columns: (3.6fr, 4.9fr, 5.4fr, 2.1fr),
  text-size: 9.7pt,
  headers: (
    [Thứ tự & Hạn chế],
    [Ảnh hưởng tới kết quả],
    [Cách khắc phục cụ thể],
    [Dự kiến],
  ),
  rows: (
    (
      [1. Chưa tách yếu tố 2×2 và mẫu ngã còn ít],
      [Chưa tách riêng nằm yên và số bo; `fall-tuner` mới hồi quy `2/2` ở `v1.0` và `6/1` với Recall `50%`/`0%` trên đĩa; chưa lặp 20 lần gõ bàn.],
      [Ghi CSI thô kèm video cho ≥ 30 ngã đệm, kỳ vọng ≥ 29/30 và nêu giới hạn 1 người; thử 4 cấu hình 2×2 dùng McNemar và kiểm định phi kém hơn biên $Delta = -5\%$, $alpha = 0","05$; chạy 20 lần gõ bàn và làm mới `fall_manifest.json`.],
      [1–2 tuần],
    ),
    (
      [2. Dữ liệu học máy lệch ngày và sụt ở 543 đoạn],
      [Lớp trống 30/11 khác ngày lớp 08/12; khi mở rộng lên 543 đoạn, độ chính xác 4 vùng giảm từ 95,6% xuống 70,3% và chưa nối bộ dò ngã.],
      [Thu phiên trống cùng ngày với các phiên có người để tách trôi nền, cân bằng lại khu bàn máy với khu phía sau rồi kiểm tra khác ngày độc lập.],
      [2–3 tuần],
    ),
    (
      [3. Ngã tự đổ không đệm ngày 29/11],
      [Người thử chủ động hãm tốc độ và tiềm ẩn nguy cơ chấn thương trong các lượt thăm dò đầu.],
      [Bắt buộc dùng đệm dày ở mọi đợt đo sau, thử nhiều tư thế ngã dưới giám sát an toàn.],
      [1–2 tuần],
    ),
    (
      [4. Chưa ghi sinh hoạt dài hạn và nhiễu ngồi nằm],
      [Chưa kiểm chứng mức ≤ 1 báo giả mỗi ngày; nhật ký 7 ngày dễ thiếu lực thống kê và dễ báo nhầm khi ngồi phịch hay nằm giường.],
      [Ghi liên tục ≥ 21–30 ngày kèm kịch bản ngồi phịch, nằm giường lặp lại; kiểm định theo sự kiện bằng McNemar hoặc Poisson bắt cặp, $alpha = 0","05$.],
      [3–4 tuần],
    ),
    (
      [5. Tốc độ ≈ 6,2 Hz, nghi phách nhịp và đồng bộ],
      [Nyquist ≈ 3,1 Hz thấp hơn dải 5–10 Hz của ngã và ngồi nằm theo tổng thuật #cite-sec(18, [Mục 2, tr. 3]) từ #cite1(9); chênh lệch trần TDM 50,1%–54,8%; chưa đo mất gói chuỗi.],
      [Đo mất gói theo chuỗi số thứ tự, lệch cập bến và nguyên nhân phách nhịp qua `measure_sync_and_tap.py`; thử giải pháp ping router khi cần nâng nhịp.],
      [1–2 tuần],
    ),
    (
      [6. Chưa đo thước, kiểm bền 12–24 h và màn hình nhỏ],
      [Chưa đo thước dây chuẩn vị trí phòng; chưa tách kiểm TDM với pin và nguồn 5 V; mới thử nhanh 20 s mỗi bo và 520 px.],
      [Đo thước dây thực địa; chạy kiểm bền nguồn 5 V liên tục 12–24 giờ bằng `measure_sync_and_tap.py`; tách kiểm nguồn và kiểm tra giao diện 320 px.],
      [1–2 tuần],
    ),
  ),
)

== Kết luận khoa học

#hang-item[*1. Kết luận về Câu hỏi 1 (Khả thi kỹ thuật nguyên mẫu):*] Nguyên mẫu 3 bo ESP32-S3 thu CSI thụ động từ một router gia đình và truyền UDP về PC giữ đúng mã NVS 1–3, đạt tốc độ thực 6,02–6,66 gói/s mỗi bo với độ lệch gói cập bến PC trung vị 100–111 ms, không ghi nhận 6 lỗi nền tảng #cite1(6) tái phát trong kiểm tra nhanh 20 s mỗi bo trên nguồn 5 V, đạt 235/235 kiểm thử đơn vị Rust gồm 62 bài tự xây dựng và 173 bài kế thừa từ RuView #cite1(6) trong đó có 18 bài nhịp sinh tồn giả lập, đồng thời gửi thành công 10/10 tin Telegram trong khoảng 1,1 s. Như vậy, tiêu chí kiểm nhanh đã đạt, còn tiêu chí kiểm bền 12–24 giờ và đo mất gói theo chuỗi số thứ tự ở Bảng 4.5 chưa được thực hiện.

#hang-item[*2. Kết luận về Câu hỏi 2 (Đối chứng 3 bo so với 1 bo):*] Hiện chưa đủ bằng chứng kết luận 3 bo giảm ≥ 50% báo giả so với 1 bo mà vẫn giữ nguyên độ nhạy. Bản thử nghiệm 29/11 mới là khảo sát 4 tệp thiếu video, mốc `safewave-v1.0` mới hồi quy trên chính 4 tệp thiếu pha gốc, và lần chạy bổ sung `fall-tuner` `6/1` trên 3 tệp ngã mới có khung CSI thô mới chỉ đạt Recall 50% trên tập huấn luyện và 0% trên tập kiểm tra. Giai đoạn tiếp theo sẽ ghi đủ biên độ, pha và video cho ≥ 30 lượt ngã có đệm với kỳ vọng ≥ 29/30, kết hợp kiểm định McNemar và phi kém hơn biên $Delta = -5\%$ ở mức $alpha = 0","05$ cho 4 cấu hình 2×2, đồng thời theo dõi ≥ 21–30 ngày sinh hoạt kèm kịch bản ngồi nằm và lặp 20 lần gõ bàn.

#hang-item[*3. Kết luận về Câu hỏi 3 (Ngữ cảnh Random Forest) và Vấn đề nghiên cứu:*] Dù tốc độ suy luận rất nhanh, đạt 15,2 µs hoặc khoảng 23,2 µs gồm trích đặc trưng ở mốc `v1.0` và 14,8 µs ở bản cập nhật 543 đoạn đều đạt yêu cầu dưới 0,1 s, độ chính xác 4 lớp đã giảm từ 95,6% trên 4 phiên tách xuống còn 70,3% trên 232 đoạn kiểm tra khi mở rộng dữ liệu cùng ngày, trong khi lớp trống ngày 30/11 vẫn thu khác ngày với các phiên có người ngày 08/12 và mô hình chưa nối vào bộ dò ngã. Vì vậy, bước xử lý tiếp theo là thu thêm phiên phòng trống cùng ngày trước khi kiểm tra độc lập khác ngày. Đối với Vấn đề nghiên cứu ở Mục 2.2, trở ngại kỹ thuật về đồng bộ 3 bo đã được giải quyết trong phạm vi kiểm nhanh 20 s mỗi bo, còn bài toán phân biệt va chạm thật với nhiễu gõ bàn hay sinh hoạt đời thực vẫn cần đo kiểm chứng ở chặng kế tiếp.
