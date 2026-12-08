#import "../common.typ": *

= THIẾT KẾ VÀ PHƯƠNG PHÁP NGHIÊN CỨU

== Cơ sở lý thuyết và sơ đồ thu phát sóng

#ipar[Hệ thống khai thác thông tin trạng thái kênh truyền Wi-Fi (CSI), gồm biên độ và độ lệch pha của từng làn sóng phụ, thông qua bộ công cụ ESP-IDF v5.2 #cite1(2) trên băng tần 2,4 GHz, băng thông 20 MHz. Mỗi gói CSI cung cấp 64 làn sóng phụ, trong đó 52 làn mang thông tin hữu ích theo chuẩn 20 MHz #cite1(14) được máy chủ giữ lại qua bộ lọc làn trống, còn 12 làn trung tâm và làn bảo vệ không mang tải. Khi cơ thể di chuyển hoặc ngã, đường truyền đa tia thay đổi làm biên độ và độ lệch pha biến động: bước đi tạo dao động nhịp nhàng, còn cú ngã gây biến động mạnh rồi chuyển sang giai đoạn nằm yên #cite-n(9, 10).]

#ipar[*Nguồn khung CSI, ranh giới thu thụ động và giới hạn tần số:* Hệ thống thu CSI thụ động từ tín hiệu sẵn có của một router Wi-Fi trong nhà, tức không phát gói thăm dò riêng để kích thích router mà khóa địa chỉ MAC của router để đón các khung quản lý và dữ liệu đang lưu thông trên kênh 2,4 GHz. Tuy vậy, để lấy đồng hồ đồng bộ TSF và gửi dữ liệu về máy chủ PC với tốc độ khoảng 6,2 gói/s mỗi bo, các mạch vẫn giữ kết nối Wi-Fi tới router và gửi gói UDP qua router trên cùng kênh truyền. Tốc độ thu thực tế đạt 6,02–6,66 Hz mỗi bo, tương ứng chu kỳ khoảng 160 ms, thấp hơn nhiều mức 85–100 Hz trong các nghiên cứu chuyên biệt #cite-n(14, 15). Theo định lý Nyquist, tốc độ khoảng 6,2 Hz chỉ tái tạo được dao động tối đa khoảng 3,1 Hz, thấp hơn dải tần 5–10 Hz của cú ngã và các động tác mạnh như ngồi phịch hay nằm xuống, trong khi các hoạt động tại chỗ nằm ở dải 0–4 Hz theo tổng thuật của Lee và cộng sự #cite-sec(18, [Mục 2, tr. 3]) trích từ RT-Fall #cite1(9). Vì vậy, bộ dò hiện dựa chủ yếu vào giai đoạn nằm yên sau va chạm thay vì phân tích trọn xung va chạm. Có thể nâng tốc độ bằng cách đặt thêm một thiết bị gửi tín hiệu ping đều đặn tới router, nhưng cách này làm mất tính thu thụ động hoàn toàn. Trên máy chủ, các luồng sóng được giữ mẫu bậc không về lưới chuẩn 10 Hz, tức 100 ms mỗi nhịp. Khi chạy trực tiếp, độ giật được tính ngay lúc gói thật vừa tới và giữ đỉnh trong 1,8 s; khi phát lại từ chuỗi 10 Hz không có gói thô hoặc trích đặc trưng học máy, các nhịp lặp làm hiệu sai phân bằng 0. Ở tốc độ 6,2 Hz, 6 nhịp tĩnh kéo dài 0,6 s chỉ ứng với khoảng 3–4 gói thật và 5 nhịp bước trong 0,5 s chỉ ứng với khoảng 3 gói thật. Do đó, Bước 1 vẫn dễ lọt xung va chạm ngắn và kiểm tra nằm yên mới tách được té ngã khỏi đi bộ liên tục, chưa phân biệt được với ngồi phịch hay nằm xuống giường.]

#ipar[*Kiến trúc nhúng trên ESP32-S3 và lý do xử lý trên PC:* Trên mỗi bo ESP32-S3 dùng FreeRTOS, tác vụ thu Wi-Fi bật chế độ bắt gói trên kênh, lọc đúng 64 làn sóng phụ rồi đóng khung nhị phân có tiêu đề 20 byte. Phần kế thừa từ RuView #cite1(6) gồm cấu trúc tiêu đề 20 byte với mã nhận diện `0xC5110001`, mã bo, số ăng-ten, số làn phụ, tần số, số thứ tự gói, chỉ số RSSI, mức nhiễu và phần dữ liệu I/Q thô. Phần tự sửa và bổ sung gồm nạp mã bo động từ bộ nhớ bền vững NVS, khóa đúng địa chỉ MAC của router đang kết nối, khóa cố định 64 làn LLTF kèm cắt bỏ 4 byte đầu nếu phần cứng báo lỗi, và chia khe phát UDP tuần tự 25 ms cho mỗi bo bám theo đồng hồ TSF. Nhờ chu kỳ quay vòng 75 ms, trần lý thuyết đạt 13,33 gói/s mỗi bo; hệ thống hoãn gửi khi bộ đệm đầy và ghim tác vụ xử lý biên lên nhân CPU 1 để tránh treo mạch. Việc hợp nhất ba bo, lọc va chạm – nằm yên, nội suy bản đồ thô 16×16 ô #cite1(11), chạy 2 mô hình Random Forest #cite1(1) gồm 64 cây, độ sâu 5 từ 40 đặc trưng và lưu nhật ký được đặt trên PC tại nhà vì từng bo lẻ không nhìn thấy dữ liệu của hai bo còn lại. Hai mô hình Random Forest chạy sau bộ dò ngã để hiển thị ngữ cảnh phòng trống hay có 1 người và 3 vùng đứng trên giao diện, chưa tham gia vào quyết định báo ngã.]

#sw-fig(
  image("../assets/fig_3_1_nguyen_ly.png", width: 82%),
  [Hình 3.1. Nguyên lý hoạt động 3 bước: 1 router phát tới 3 bo thu, vòng gửi TDM và giữ mẫu nhịp 10 Hz.],
)

== Thiết kế hệ thống và cách phát hiện té ngã

#ipar[Ba bo ESP32-S3 được đặt cố định thành hình tam giác tại khu bàn máy tính và hai góc phía sau trong các đợt đo 29/11–08/12, cùng kết nối một router Wi-Fi 2,4 GHz và dùng nguồn 5 V cố định. Máy tính tại nhà giữ mẫu đồng bộ về nhịp 10 Hz và chạy bộ dò trung tâm theo quy trình 6 bước như trình bày ở Bảng 3.1, Hình 3.2, Bảng 3.2, Hình 3.3 và Bảng 3.3.]

#ipar[Ở Bước 1, hệ thống mở trạng thái theo dõi khi bất kỳ nhánh nào trong 4 nhánh va chạm song song ở Bảng 3.2 vượt ngưỡng đã nhân với hệ số nâng ngưỡng. Hệ số này mặc định là 1,00x, sau tối ưu là 1,029x và tăng tối đa đến 1,12x; hệ số càng cao thì bộ dò càng bớt nhạy với nhiễu nhẹ. Sau va chạm, nếu người thử chuyển sang nằm yên mà không có bước đi đều nhịp tiếp theo, hệ thống chuyển sang trạng thái nghi ngờ té ngã, phát còi trên trình duyệt và đếm ngược 10, 20 hoặc 30 s trước khi gửi tin nhắn Telegram hai chiều #cite1(8).]

#par(justify: true)[#text(size: 11pt)[*Giải thích các chỉ số dùng trong Bảng 3.2, Bảng 3.3 và Hình 4.3:* *Biên độ chuẩn hóa* là thước đo độ biến động của biên độ sóng Wi-Fi giữa hai gói liên tiếp kết hợp với độ lệch chuẩn của 16 gói gần nhất, giá trị giới hạn từ 0 đến 2. *Độ giật* là mức tăng vọt dương tức thời của biên độ chuẩn hóa so với nhịp liền trước. *Độ vọt biên độ* là phần đỉnh dao động vượt lên trên mức làm mượt hiện tại sau khi trừ nhiễu nền. *Năng lượng dB* là phương sai trượt của phổ biên độ lô-garít ở dải tần cao. *Xung năng lượng* là mức nhảy tương đối của tổng biên độ thô so với trung bình trượt của chính nó, được giữ đỉnh trong 1 s và giới hạn từ 0 đến 2. *Năng lượng tại bo* là phương sai trượt 10–20 gói của pha sóng trên làn biến động nhất, được tính trực tiếp tại nhân CPU 1 của ESP32-S3 và gửi về qua gói `0xC5110002` kế thừa từ RuView. *Sốc pha* đo độ lệch trung bình theo đơn vị rad của hiệu pha giữa hai gói kề nhau sau khi đã khử sai số tần số và thời gian lấy mẫu rồi trừ phần nhiễu nền tĩnh. *Tỷ số năng lượng sau va chạm* lấy năng lượng dB làm mượt từ sau 650 ms chia cho đỉnh năng lượng dB lúc va chạm để kiểm tra xem phòng đã lắng xuống hay chưa. *Đổi tư thế* đo mức thay đổi hình dạng vector biên độ làm mượt sau va chạm so với nền tĩnh trước đó. *Điểm nghi ngờ tổng hợp* nằm trong khoảng 0 đến 1, kết hợp có trọng số mức va chạm, sốc pha và độ nằm yên qua các bo, trong đó mức 0,72 tương ứng 72%.]]

#sw-fig(
  image("../assets/fig_3_2_tam_giac.png", width: 80%),
  [Hình 3.2. Sơ đồ 1 bộ phát tới 3 bo thu và 3 vùng đứng định tính trong phòng thử nghiệm.],
)

#sw-tbl(
  title: [Bảng 3.1. Thông số phần cứng và cấu hình hệ thống],
  columns: (3.8fr, 12.2fr),
  text-size: 10pt,
  headers: (
    [Thành phần],
    [Thông số thiết kế và trạng thái kiểm chứng],
  ),
  rows: (
    (
      [Mạch cảm biến],
      [03 bo ESP32-S3 bản 0.2, PSRAM 8 MB, Flash 16 MB; đọc mã 1–3 từ NVS, dùng nguồn 5 V cố định.],
    ),
    (
      [Thu phát & chia khe],
      [1 router Wi-Fi 2,4 GHz, 64 làn phụ với 52 làn mang tải ở 20 MHz; thu CSI thụ động và gửi UDP theo khe 25 ms/bo, chu kỳ 75 ms.],
    ),
    (
      [Máy chủ & phát lại],
      [Máy chủ Rust đồng bộ giữ mẫu 10 Hz; bản đồ nội suy 16×16 ô; công cụ phát lại `fall-tuner` lưu cấu hình tham số.],
    ),
    (
      [Học máy ngữ cảnh],
      [Mỗi phiên gồm 5 s chuẩn bị và 10 s thu mẫu, trượt cửa sổ 2 s mỗi 0,3 s với độ chồng lấp 85%; dùng 2 mô hình Random Forest 64 cây, sâu 5, 40 đặc trưng.],
    ),
    (
      [Giao diện & cảnh báo],
      [Giao diện hết tràn khung ở bề rộng 520 px trên máy tính, chưa thử màn hình 320 px; đếm ngược Telegram 10, 20 hoặc 30 s, mặc định 20 s.],
    ),
  ),
)

#sw-tbl(
  title: [Bảng 3.2. Bốn nhánh phát hiện va chạm song song ở Bước 1],
  columns: (3.8fr, 12.2fr),
  text-size: 9.8pt,
  headers: (
    [Nhánh va chạm],
    [Ngưỡng cơ sở trước và sau chỉnh `fall-tuner` (nhân thêm hệ số 1,00x mặc định hoặc 1,029x sau chỉnh, trần 1,12x)],
  ),
  rows: (
    (
      [1. Tiêu chuẩn chính],
      [Độ giật ≥ 0,072, sau chỉnh 0,075 • Biên độ ≥ 0,175, sau chỉnh 0,1801 • Năng lượng dB ≥ 0,65, sau chỉnh 0,626.],
    ),
    (
      [2. Bùng nổ năng lượng],
      [Năng lượng dB tăng vọt ≥ 2,0 và gấp ≥ 2,8 lần mức nền trước đó, kèm độ giật ≥ 0,050 và biên độ ≥ 0,150.],
    ),
    (
      [3. Xung mạnh từ bo],
      [Năng lượng tại bo ≥ 14,0, sau chỉnh 13,4, kèm năng lượng dB ≥ 0,75 và biên độ ≥ 0,140.],
    ),
    (
      [4. Vọt biên độ phụ trợ],
      [Độ vọt biên độ ≥ 0,075, độ giật ≥ 0,056, biên độ ≥ 0,155 và có bùng nổ dB, cộng ít nhất 1 dấu hiệu: xung năng lượng ≥ 0,18, tụt RSSI ≥ 3,5 dB hoặc sốc pha tức thời ≥ 0,50 rad.],
    ),
  ),
)

#note-par(size: 11pt)[Cách đọc ngưỡng và vai trò sốc pha: Các giá trị sau chỉnh là 0,075; 0,1801; 0,626 và 13,4 do `fall-tuner` tối ưu trực tiếp cho ngưỡng cơ sở; khi chạy thật, bộ dò mới lấy các số này nhân thêm hệ số nâng ngưỡng 1,029x, chẳng hạn độ giật hiệu dụng đạt khoảng 0,0772. Ở Bước 1, sốc pha ≥ 0,50 rad chỉ là điều kiện tùy chọn ở Nhánh 4; ở Bước 3, sốc pha cực đại ≥ 0,25 rad trên ít nhất 2 bo hoặc ≥ 0,35 rad trên 1 bo chính cũng là chứng cứ tùy chọn ngang hàng với biên độ, năng lượng dB và tụt RSSI, nhờ vậy bộ dò vẫn hoạt động khi tệp phát lại thiếu mảng pha gốc.]

#sw-fig(
  image("../assets/fig_3_3_trang_thai.png", width: 76%),
  [Hình 3.3. Quy trình xử lý sáu bước của bộ dò trung tâm 3 mạch.],
)

#sw-tbl(
  title: [Bảng 3.3. Sáu bước xử lý té ngã và phản hồi của bộ dò trung tâm 3 mạch],
  columns: (4.3fr, 11.7fr),
  text-size: 9.8pt,
  headers: (
    [Bước xử lý],
    [Ý nghĩa và điều kiện kích hoạt],
  ),
  rows: (
    (
      [1. Va chạm 4 nhánh],
      [Kích hoạt khi 1 trong 4 nhánh ở Bảng 3.2 vượt ngưỡng nhân hệ số 1,00x mặc định hoặc 1,029x sau chỉnh; sốc pha ≥ 0,50 rad chỉ dùng tùy chọn ở Nhánh 4.],
    ),
    (
      [2. Kiểm tra nằm yên],
      [Sau va chạm, tín hiệu hạ tĩnh từ 650 ms hoặc 900 ms nếu còn năng lượng cao tần, giữ ≥ 6 nhịp trên lưới 10 Hz đến mốc ≥ 1,55 s với tỷ số năng lượng sau va chạm ≤ 0,401–0,42 và đổi tư thế ≥ 0,052–0,056.],
    ),
    (
      [3. Đối chiếu chéo & sốc pha],
      [Ưu tiên ≥ 2 bo đồng thuận ở mốc ≥ 1,55 s kèm chứng cứ biên độ, năng lượng dB, tụt RSSI hoặc sốc pha tùy chọn ≥ 0,25 rad; nếu 3 bo trực tuyến mà chỉ 1 bo chính kích hoạt thì cần ≥ 1,65 s và sốc pha tùy chọn ≥ 0,35 rad.],
    ),
    (
      [4. Chặn đi bộ đều],
      [Khiên nhận diện bước đi trước va chạm sau 7–8 nhịp; hủy toàn phòng sớm từ 0,80 s nếu có 5 nhịp bước và hủy từng bo ở 1,60–1,90 s hoặc khi người thử rời phòng.],
    ),
    (
      [5. Tự tắt phục hồi],
      [Tự tắt cảnh báo nếu người đứng dậy vận động lại hoặc phòng trống ≥ 8 s sau mốc 15 s. Tuy vậy, nếu người ngã cựa quậy tại chỗ đủ 8 s mà chưa đứng dậy được, cảnh báo có thể bị hủy nhầm.],
    ),
    (
      [6. Còi web & Telegram],
      [Phát còi trình duyệt và gửi tin Telegram; người nhận bấm 'Đã kiểm tra' để tắt còi hoặc bấm 'Báo nhầm' để tăng hệ số ngưỡng thêm 4% tới trần 1,12x.],
    ),
  ),
)

== Quy trình thực nghiệm, giao thức đo và phần tự làm

#ipar[*Nguồn kế thừa, đối chiếu Git và phần tự làm:* Đề tài sử dụng ESP-IDF v5.2 #cite1(2) và xuất phát từ mã nguồn mở RuView theo giấy phép MIT tại commit gốc `bc5408b` ngày 08/03/2026 #cite1(6). Phiên bản công bố ngày 08/12/2026 mang nhãn `safewave-v1.0` (đã đồng bộ lên kho mã `github.com/tdat27/Safewave`) giữ nguyên giấy phép MIT và loại bỏ toàn bộ các thành phần cũ không dùng như phần mềm Python cũ, 6 crate không dùng, giao diện cũ, Docker và tài liệu kế hoạch; đối chiếu Git ghi nhận 836 tệp thay đổi với `+38.415 / -642.994` dòng. Trong khối mã chức năng giữ lại của firmware, máy chủ Rust, kịch bản và giao diện, hệ thống gồm 13 tệp sửa đổi từ mã gốc gồm 10 tệp firmware và 3 tệp Rust tăng thêm `+2.210 / -1.324` dòng, cùng 9 tệp tạo mới với tổng cộng *17.697 dòng*, gồm 17.693 dòng thuộc 8 tệp mã, giao diện và kịch bản mới cộng 4 dòng trong tệp phân vùng nhớ `partitions_custom.csv`, tổng cộng 22 tệp lưu vết trong nhãn `safewave-v1.0`. Riêng kịch bản `scripts/measure_sync_and_tap.py` phục vụ đo bền 12–24 giờ, đếm mất gói theo chuỗi và lặp 20 lần gõ bàn được viết bổ sung sau mốc nhãn và chưa chạy trên mạch thật. Tôi trực tiếp thiết kế kiến trúc, lắp ráp, nạp 3 mạch, thực hiện toàn bộ thực nghiệm và chịu trách nhiệm khoa học; công cụ AI hỗ trợ sinh khung mã ban đầu, tái cấu trúc mô-đun dài, sinh bộ kiểm thử đơn vị theo chỉ đạo của tôi và phản biện lập luận báo cáo.]

#ipar[*Điều kiện phòng và vị trí bố trí mạch:* Thí nghiệm đặt tại phòng riêng ở Ninh Hòa, Khánh Hòa, dùng 1 router 2,4 GHz và nguồn 5 V, chia không gian theo 3 vùng đứng định tính gồm *Khu bàn máy*, *Trung tâm phòng* và *Khu phía sau*. Các kích thước hình học ước lượng trước đó được lược bỏ khỏi báo cáo và hình vẽ vì chưa đo thước dây thật. Trong suốt đợt đo 29/11–08/12, vị trí thật của 3 bo đặt tại bàn máy và hai góc sau phòng được giữ cố định; riêng trên bản đồ giao diện web từ 30/11, thao tác kéo biểu tượng khiến vị trí hiển thị của Mạch 2 và Mạch 3 dịch lên ranh giới vùng trung tâm, còn nhãn lớp đứng `rear` vẫn luôn gắn đúng theo vị trí người thử đứng ở khu phía sau.]

#sw-tbl(
  title: [Bảng 3.4. Giao thức các đợt ghi dữ liệu thực tế và hồi quy tham số (29/11 – 08/12/2026)],
  columns: (3.2fr, 2.7fr, 2.1fr, 4.3fr, 3.7fr),
  text-size: 9.8pt,
  headers: (
    [Đợt đo & Kịch bản],
    [Mục đích],
    [Người thực hiện],
    [Số lượt & Thời lượng],
    [Phiên bản mã & Ngưỡng],
  ),
  rows: (
    (
      [29/11: Ngã Lượt 1],
      [Khảo sát sơ bộ đối chứng],
      [Tôi (1 người)],
      [1 lượt • 17,60 s, tự đổ không đệm],
      [Bản 29/11, ≈ 28,2 dòng/s; 1,1025x],
    ),
    (
      [29/11: Ngã Lượt 2],
      [Khảo sát và chỉnh ngưỡng nằm yên],
      [Tôi (1 người)],
      [1 lượt • 11,41 s, tự đổ không đệm],
      [Bản 29/11, ≈ 29,8 dòng/s; 1,05x],
    ),
    (
      [29/11: Đi bộ 1 người],
      [Khảo sát sơ bộ đối chứng],
      [Tôi (1 người)],
      [1 lượt • 19,13 s, đi lại trong phòng],
      [Bản 29/11, ≈ 28,5 dòng/s; 1,2544x],
    ),
    (
      [29/11: Đi bộ 2 người],
      [Khảo sát và chỉnh nút 'Báo nhầm'],
      [Tôi + 1 người],
      [1 lượt • 15,08 s, cảnh báo bật sẵn],
      [Bản 29/11, ≈ 28,4 dòng/s; 1,22x],
    ),
    (
      [30/11 & 08/12: Mẫu học máy],
      [6 phiên học, 4 phiên kiểm tách phiên],
      [Tôi (1 người)],
      [10 phiên: 99 đoạn trống 30/11 + 234 đoạn 1 người 08/12 = 333 đoạn],
      [Mô hình v2, lưới 10 Hz, lọc đồng bộ ≥ 50%],
    ),
    (
      [08/12: Quét #box[`fall-tuner`] mốc `v1.0`],
      [Kiểm thử hồi quy trên 4 tệp 29/11],
      [Chạy ngoại tuyến],
      [1.322 ứng viên, thiếu mảng pha gốc],
      [Ngưỡng chỉnh: 1,029x, xác nhận 1,55 s, hủy bo 1,60 s],
    ),
  ),
)

#note-par(size: 11pt)[Ghi chú: Ở mỗi phiên học máy, bộ đệm 2,0 s được nạp sẵn trong 5 s chuẩn bị rồi trượt mỗi 0,3 s trong khoảng 10 s, tạo tối đa 34 đoạn mỗi phiên. Bốn tệp 29/11 đều do tôi thực hiện trước khi chạy hồi quy `fall-tuner` trên chính 4 tệp này; các phiên mở rộng thêm sau mốc `safewave-v1.0` trong ngày 08/12 được trình bày cụ thể ở Chương 4.]

#placeholder-note[\[Vị trí dự kiến ảnh chụp thực tế 3 bo ESP32-S3 và router Wi-Fi trong phòng thử nghiệm.\]]

== Rủi ro tiềm ẩn, quyền riêng tư và biện pháp an toàn

#hang-item[• *An toàn vật lý khi thử nghiệm:* Hai lượt ngã thăm dò ngày 29/11 ở Bảng 3.4 được thực hiện theo kiểu tự đổ người không có đệm. Nhận thấy cách thử này tiềm ẩn chấn thương và khiến người thử tự hãm tốc độ làm sai lệch xung va chạm, đề tài đặt quy tắc bắt buộc lót đệm dày và có người quan sát cho mọi đợt đo kế tiếp, tuyệt đối không thử trên người cao tuổi.]

#hang-item[• *Quyền riêng tư và đồng thuận:* Hệ thống không dùng camera và không thu âm; toàn bộ sóng CSI thô được lưu và xử lý cục bộ tại nhà, chỉ gửi tin nhắn văn bản qua Telegram. Tuy nhiên, do sóng CSI phản ánh chuyển động của mọi người trong vùng phủ sóng, việc lắp đặt trong gia đình cần thông báo và có sự đồng thuận của các thành viên cùng chung sống.]

#hang-item[• *Mất điện, mất mạng và giới hạn y tế:* Khi một bo mất sóng quá 10 s, máy chủ tự giảm số bo trực tuyến đang theo dõi. Nếu mất Internet nhưng Wi-Fi nội bộ và máy tính vẫn có điện, việc dò ngã và còi trình duyệt vẫn chạy bình thường, chỉ tạm ngừng gửi Telegram; nếu mất điện toàn nhà, hệ thống ngừng hoạt động và cần bộ lưu điện dự phòng. Thiết bị chỉ hỗ trợ cảnh báo sớm, không thay thế thiết bị y tế hay người chăm sóc trực tiếp.]
