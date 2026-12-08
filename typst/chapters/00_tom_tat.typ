#import "../common.typ": *

#pagebreak()
#heading(level: 1, numbering: none, outlined: true)[TÓM TẮT DỰ ÁN]

#ipar[*Tính mới:* Các nghiên cứu Wi-Fi CSI trên ESP32 trước đây thường dùng cặp 2 bo một đường truyền, một bo đơn, hoặc nghiên cứu định vị và nhận dạng hành vi dạng tiền ấn phẩm #cite-n(4, 13, 14, 15). SafeWave dùng ba bo ESP32-S3 chạy chung mã nguồn để thu CSI thụ động từ một router gia đình, không tự phát gói thăm dò mà chỉ gửi dữ liệu UDP về máy tính theo dõi té ngã. Mỗi bo mang mã 1–3 trong bộ nhớ bất biến (NVS), kết hợp chia khe gửi UDP theo thời gian (TDM), bộ dò nhiều giai đoạn, phát lại ngoại tuyến và cảnh báo Telegram hai chiều.]

#ipar[*Tính khoa học:* Ba bo thu biến động biên độ và độ lệch pha trên 64 sóng mang phụ, gồm 52 sóng mang thông tin, từ một router #cite-n(9, 10) và sửa lỗi đồng bộ đa mạch trên bộ khung mã nguồn mở #cite1(6). Kiểm nhanh đạt 6,02–6,66 gói/s mỗi bo, độ lệch gói 100–111 ms, 10/10 tin Telegram và 235/235 kiểm thử đơn vị; riêng thử nghiệm 12–24 giờ chưa thực hiện. Vì tốc độ thực ≈ 6,2 gói/s cho tần số giới hạn Nyquist ≈ 3,1 Hz < 5–10 Hz của cú ngã #cite-sec(18, [tr. 3]), bộ dò dựa chủ yếu vào pha nằm yên sau va chạm; bốn tệp 29/11 còn thiếu mảng pha gốc khi phát lại. Mô hình cây quyết định Random Forest #cite1(1) nhận diện phòng trống và 3 vùng đứng (4 lớp) đạt 95,6% với 333 đoạn tại mốc `safewave-v1.0`, giảm còn 90,1% nhận diện có người và 70,3% phân loại vùng khi mở rộng lên 543 đoạn trên đĩa, làm nền đối chứng 1 với 3 bo.]

#ipar[*Tính thực tiễn:* SafeWave tận dụng router Wi-Fi 2,4 GHz sẵn có cùng một máy tính chạy nền xử lý cục bộ. Giải pháp bảo vệ quyền riêng tư do không ghi hình và thu âm, không cần đeo hay sạc pin, hoạt động độc lập ánh sáng, hướng tới phòng ngủ hoặc nhà vệ sinh nhưng cần đo kiểm thêm từng loại phòng. Dữ liệu sóng giữ hoàn toàn tại nhà; hệ thống chỉ gửi Telegram hai chiều khi không có người tắt còi.]

#ipar[*Tính cộng đồng:* Dự án hướng tới người cao tuổi sống một mình và gia đình có người thân đi làm xa để cảnh báo sớm nguy cơ nằm bất động sau té ngã. Nguyên mẫu mở theo giấy phép MIT, kế thừa từ RuView #cite1(6) tại nhãn `safewave-v1.0` trên `github.com/cantrolla/ruview`, giúp cộng đồng thu thêm dữ liệu kiểm chứng. Hệ thống chỉ hỗ trợ cảnh báo sớm, không thay thế thiết bị y tế hay người chăm sóc.]
