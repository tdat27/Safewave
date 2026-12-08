#import "../common.typ": *

#pagebreak()
= LÍ DO CHỌN DỰ ÁN

#ipar[Té ngã ở người cao tuổi thường gây chấn thương nặng và làm tăng nguy cơ nằm bất động kéo dài khi sống một mình. Theo trang thông tin về té ngã của Tổ chức Y tế Thế giới (WHO), cập nhật ngày 21/10/2026 và truy cập đối chiếu ngày 08/12/2026 #cite1(12), ước tính Global Health Estimates năm 2023 toàn cầu có khoảng 842.000 ca tử vong do té ngã. Đây là nguyên nhân gây tử vong đứng thứ hai trong các tai nạn không chủ ý, trong đó khoảng 71% trường hợp xảy ra ở nhóm từ 60 tuổi trở lên #cite1(12). Tại Việt Nam, khảo sát trên 3.038 người cao tuổi tại huyện Vũ Thư, tỉnh Thái Bình ghi nhận 35,3% từng bị ngã và 47,8% thuộc nhóm nguy cơ cao #cite1(7).]

#ipar[Tuy vậy, các công nghệ giám sát phổ biến vẫn gặp nhiều rào cản khi đặt trong không gian riêng tư như phòng ngủ hay nhà vệ sinh #cite1(16). Tổng quan của Newaz và Hanada #cite1(16) cùng khảo sát radar của Hu và cộng sự #cite1(17) cho thấy camera gây lo ngại về quyền riêng tư và dễ suy giảm hiệu quả khi thiếu sáng hoặc bị che khuất #cite-n(16, 17). Trong khi đó, thiết bị đeo dễ bị quên đeo, bị tháo lúc tắm hoặc quên sạc pin #cite-n(16, 17). Cảm biến hồng ngoại thụ động (PIR) chỉ cho tín hiệu bật–tắt đơn giản nên khó nhận biết tư thế nằm yên #cite1(16); còn radar chuyên dụng tuy giữ được riêng tư và không phụ thuộc ánh sáng nhưng đòi hỏi phần cứng chuyên biệt và xử lý tín hiệu phức tạp #cite-n(16, 17).]

#ipar[Nhiều công trình đã chứng minh cơ thể người làm nhiễu loạn thông tin trạng thái kênh truyền Wi-Fi (CSI) đủ để phát hiện té ngã #cite-n(9, 10) hoặc suy luận tư thế #cite1(3), và có thể khai thác trên vi điều khiển phổ thông ESP32 hoặc card mạng Intel 5300 #cite-n(4, 5, 13), dù kết quả còn phụ thuộc đặc điểm từng không gian nhà ở #cite1(18). Vì giải pháp sử dụng ba bo thu kèm một máy tính chạy nền, mục tiêu của đề tài không phải tối giản chi phí phần cứng mà tập trung theo đuổi ba lợi thế: *bảo vệ quyền riêng tư* vì không ghi hình và không thu âm, *không phụ thuộc việc người già phải nhớ đeo hay sạc pin*, và tận dụng router Wi-Fi sẵn có. Trên cơ sở đó, đề tài giải quyết trước bài toán khả thi kỹ thuật khi ghép ba bo thu CSI thụ động từ tín hiệu của một router chạy đồng bộ và gửi cảnh báo Telegram, tạo nền tảng để chặng sau đối chứng xem ba bo có giảm báo giả so với một bo hay không.]

#sw-tbl(
  title: [Bảng 1.1. So sánh đặc điểm kỹ thuật, tính riêng tư và tính tiện dụng các hướng giám sát trong nhà],
  columns: (2.8fr, 3.3fr, 4.7fr, 4.2fr),
  text-size: 9.8pt,
  headers: (
    [Nhóm giải pháp],
    [Ưu điểm chính],
    [Hạn chế theo tài liệu],
    [Hướng SafeWave đặt ra],
  ),
  rows: (
    (
      [Camera AI trong nhà],
      [Quan sát trực quan tư thế khi đủ sáng],
      [Lo ngại quyền riêng tư; giảm hiệu quả khi thiếu sáng hoặc bị che khuất #cite-n(16, 17)],
      [Không ghi hình, không thu âm; hoạt động độc lập ánh sáng],
    ),
    (
      [Thiết bị đeo],
      [Đo trực tiếp chuyển động; dùng được ngoài trời],
      [Dễ quên đeo lúc ngủ hoặc tắm; ngại sạc pin hằng ngày #cite-n(16, 17)],
      [Gắn cố định trong phòng, không cần đeo hay sạc trên người],
    ),
    (
      [Hồng ngoại PIR và Radar y tế],
      [Không ghi hình; radar không phụ thuộc ánh sáng #cite-n(16, 17)],
      [PIR ít chiều tín hiệu, khó bắt nằm yên #cite1(16); radar cần phần cứng riêng #cite-n(16, 17)],
      [Tận dụng hạ tầng Wi-Fi 2,4 GHz sẵn có trên vi điều khiển phổ thông],
    ),
    (
      [Wi-Fi CSI đơn tuyến hoặc card PC],
      [Thu CSI từ cặp 2 ESP32 #cite-n(4, 13) hoặc card Intel 5300 #cite1(5)],
      [Một đường truyền phụ thuộc hướng ngã #cite-n(9, 10); thử ở bố cục đơn #cite1(13); card PC cồng kềnh #cite1(5)],
      [Ghép 3 bo thu đa góc từ 1 router và xử lý cục bộ trên máy tính để đối chứng 1 với 3 bo],
    ),
  ),
)
