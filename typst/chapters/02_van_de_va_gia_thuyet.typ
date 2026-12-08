#import "../common.typ": *

= CÂU HỎI NGHIÊN CỨU, VẤN ĐỀ NGHIÊN CỨU, GIẢ THUYẾT KHOA HỌC

== Câu hỏi nghiên cứu

#par(justify: true)[#text(fill: heading-dark)[*Ba câu hỏi nghiên cứu được tách theo từng mức kiểm chứng:*]]

#hang-item[*1. Câu hỏi 1 — Khả thi kỹ thuật nguyên mẫu:*] Có thể dùng ba vi điều khiển ESP32-S3 thu CSI thụ động từ tín hiệu của một router gia đình, không phát gói thăm dò riêng và truyền dữ liệu UDP về máy chủ qua router, để thu dữ liệu đồng bộ từ ba vị trí, vận hành bộ dò nhiều giai đoạn và gửi cảnh báo hai chiều qua Telegram hay không?

#hang-item[*2. Câu hỏi 2 — Kiểm chứng đối chứng ở chặng sau:*] Khi giữ nguyên cùng một tập dữ liệu CSI thô, việc đối chiếu chéo ba bo thu có làm giảm tỷ lệ báo động giả sinh hoạt so với chỉ dùng một bo đơn lẻ đã tắt cổng đồng thuận đa mạch mà vẫn giữ được độ nhạy phát hiện té ngã hay không?

#hang-item[*3. Câu hỏi 3 — Nhận diện ngữ cảnh phòng:*] Mô hình Random Forest trên cửa sổ sóng 2 giây đồng bộ ba bo có phân biệt được phòng trống với có 1 người và phân loại 3 vùng đứng thành tổng 4 lớp ngữ cảnh trên phiên thu độc lập khác ngày với thời gian xử lý dưới 0,1 giây hay không?

== Vấn đề nghiên cứu

#ipar[Bài toán thực tiễn và khoa học của đề tài gồm hai phần. Thứ nhất là đưa ba bo Wi-Fi nhúng phổ thông vào vận hành đồng bộ ổn định, bảo vệ riêng tư mà không cần đeo thiết bị, kèm cảnh báo hai chiều tin cậy. Thứ hai là giảm tối đa báo động giả trong sinh hoạt thường ngày mà vẫn bắt được biến cố té ngã thật. Cụ thể, đề tài đối mặt hai trở ngại cốt lõi. Khi thử trên một bo đơn lẻ, tôi ghi nhận quan sát ban đầu là vô tình gõ nhẹ mặt bàn đặt bo cũng kích hoạt báo rung giống tín hiệu ngã; nội dung này chưa thu tệp đo lặp 20 lần đối chứng giữa một bo và ba bo. Bên cạnh đó, bộ khung mã nguồn mở tham khảo #cite1(6) chưa chạy đồng bộ được ba bo do mắc sáu lỗi nền tảng, trong đó ba lỗi đầu cản trực tiếp việc ghép đa bo, còn ba lỗi sau thuộc phần hiển thị RSSI, giao diện hẹp và khung xương giả (Bảng 4.4).]

== Mục tiêu kiểm chứng, giả thuyết khoa học và tiêu chí kiểm chứng

#hang-item[*• Mục tiêu kiểm chứng cho Câu hỏi 1:*] Xử lý sáu lỗi nền tảng trên bộ khung #cite1(6), gán mã bo 1–3 trong bộ nhớ NVS, chia khe gửi UDP 25 ms/bo và cấp nguồn 5 V để ba bo thu đồng bộ dữ liệu CSI. Hệ thống cần đo được tốc độ thu thực, mức chênh lệch trần TDM và độ lệch thời điểm gói về máy tính giữa ba bo, vận hành bộ dò nhiều giai đoạn và gửi tin Telegram hai chiều ổn định.

#hang-item[*• Giả thuyết khoa học cho Câu hỏi 2:*] Khi thiết kế thử nghiệm đối chứng bốn cấu hình *2 × 2* trên cùng dữ liệu thô, gồm cấu hình 1 bo tắt cổng đồng thuận đa mạch để chạy riêng từng mạch M1, M2, M3 và báo cả từng mạch lẫn trung bình so với cấu hình 3 bo, kết hợp hai mức có hoặc không kiểm tra pha nằm yên, cấu hình 3 bo có kiểm tra nằm yên đạt tỷ lệ báo động giả theo sự kiện thấp hơn đáng kể, *giảm ≥ 50%* với *p < 0,05*, trong khi độ nhạy *phi kém hơn* theo biên $Delta = -5\%$.

#hang-item[*• Giả thuyết cho Câu hỏi 3:*] Tập 40 đặc trưng rút trích từ cửa sổ 2 giây đồng bộ ba bo giúp hai mô hình Random Forest đạt độ chính xác ≥ 90% cho 4 lớp ngữ cảnh gồm phòng trống và 3 vùng đứng trên phiên thu khác ngày trong thời gian < 0,1 s mỗi cửa sổ. Kết quả ngữ cảnh hiện chưa can thiệp vào quyết định báo ngã và dự kiến mở rộng nhận 2–3 người ở giai đoạn sau.

#par(justify: true)[#text(fill: heading-dark)[*Tiêu chí kiểm chứng cho ba câu hỏi:*]]

#hang-item[*1. Tiêu chí cho Câu hỏi 1:*] Mức *kiểm nhanh đã thử* yêu cầu ba bo giữ đúng mã NVS 1–3, đo được tốc độ thu thực, mức chênh lệch trần TDM và độ lệch gói trên máy tính, không tái phát sáu lỗi nền tảng trong 20 s/bo, vượt qua bộ kiểm thử đơn vị gồm phần tôi chỉ đạo, phần AI sinh và phần kế thừa từ RuView #cite1(6) kèm hồi quy 4 tệp lưu sẵn, và gửi đạt 10/10 tin Telegram. Mức *kiểm bền chưa thực hiện* yêu cầu chạy liên tục *12–24 giờ* không tự khởi động lại, đo tỷ lệ mất gói theo số thứ tự và độ trôi đồng bộ dài hạn (Bảng 4.5).

#hang-item[*2. Tiêu chí cho Câu hỏi 2:*] Cấu hình *1 bo* được định nghĩa là tắt cổng đồng thuận đa mạch để chạy riêng từng mạch M1, M2, M3 trên cùng dữ liệu thô và báo cáo cả kết quả từng mạch lẫn trung bình. Về độ nhạy, thử nghiệm thu tối thiểu 30 lượt ngã có đệm kèm video để đạt *Clopper–Pearson cận dưới ≥ 80%* ở khoảng tin cậy 95%, tức ≥ 29/30 lượt ứng với khoảng 82,8%–99,9%, vì mức 24/30 chỉ cho cận dưới 61,4%. Phương pháp kiểm định kết hợp *McNemar bắt cặp* ở mức $alpha = 0","05$ với *kiểm định phi kém hơn* biên $Delta = -5\%$ dựa trên khoảng tin cậy 95% của hiệu độ nhạy bắt cặp, đồng thời ghi nhận giới hạn mẫu chưa độc lập hoàn toàn nếu cả 30 lượt do cùng một người thực hiện. Về báo động giả, do nhật ký 7 ngày dễ có nhiều ngày không phát sinh báo động làm Wilcoxon ghép cặp thiếu lực, thử nghiệm cần kéo dài theo dõi sinh hoạt *≥ 21–30 ngày liên tục* kết hợp chuỗi động tác ngồi phịch, nằm giường, cúi nhặt lặp lại nhiều lần. Việc kiểm định thực hiện *theo từng sự kiện* bằng phép thử *McNemar* hoặc tỷ lệ *Poisson bắt cặp* ở mức $alpha = 0","05$ để xác nhận giảm ≥ 50% báo giả và đạt *≤ 1 báo giả/ngày*.

#hang-item[*3. Tiêu chí cho Câu hỏi 3:*] Mô hình đạt độ chính xác ≥ 90% cho 4 lớp gồm phòng trống và 3 vùng đứng trên phiên thu kiểm tra *khác ngày* độc lập với tốc độ < 0,1 s mỗi cửa sổ.

#par(justify: true)[#text(size: 12pt, style: "italic")[*Cơ sở tham chiếu:* Các mốc ≥ 80% và ≥ 90% tham khảo độ chính xác tính *theo từng lượt* của WiFall #cite1(10) với 90%–94% và báo giả 13%–15%, RT-Fall #cite1(9) cải thiện +14% độ nhạy và +10% đặc hiệu, cùng hệ thống cặp phát–thu 2 bo ESP32 một đường truyền đạt 87,50%–93,10% #cite1(13). Vì các tài liệu này không tính theo ngày nên ngưỡng ≤ 1 báo giả/ngày là chỉ tiêu thực dụng tự đặt cho sinh hoạt gia đình.]]
