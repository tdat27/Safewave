# NHẬT KÝ NGHIÊN CỨU KHOA HỌC

**CUỘC THI KHOA HỌC KỸ THUẬT CẤP TRƯỜNG / CẤP TỈNH NĂM HỌC 2026 – 2027**

**Đề tài:** *SafeWave – Hệ thống giám sát an toàn, phát hiện té ngã và cảnh báo y tế khẩn cấp bảo vệ quyền riêng tư qua sóng Wi-Fi (CSI)*

---

## THÔNG TIN CHUNG VỀ DỰ ÁN

| Hạng mục | Nội dung |
| :--- | :--- |
| **Tên đề tài** | SafeWave: Hệ thống giám sát an toàn, phát hiện té ngã và cảnh báo y tế khẩn cấp không xâm phạm quyền riêng tư qua sóng Wi-Fi (CSI) |
| **Người thực hiện** | Nguyễn Phạm Tuấn Đạt |
| **Lĩnh vực nghiên cứu** | Hệ thống nhúng |
| **Thời gian thực hiện** | Từ ngày 10/09/2026 đến ngày 07/12/2026 |
| **Địa điểm thực nghiệm** | Phòng riêng tại Ninh Hòa, Khánh Hòa; 3 mạch đặt theo hình tam giác tại khu bàn máy tính, góc trái phía sau và góc phải phía sau (chưa đo thước tọa độ phòng theo từng centimet) |
| **Nền tảng phần cứng** | 03 bo mạch vi điều khiển ESP32-S3 (phiên bản phần cứng 0.2, bộ nhớ đệm PSRAM 8 MB, bộ nhớ lưu trữ Flash 16 MB), bộ phát Wi-Fi 2,4 GHz sẵn có, nguồn điện 5 V ổn định, máy tính xử lý trung tâm |
| **Ngôn ngữ & Công cụ** | C/C++ trên bộ công cụ ESP-IDF v5.2 (cho mạch nhúng), Rust (cho máy chủ xử lý thời gian thực), Python (cho công cụ cài đặt, cầu nối Telegram và kiểm thử), HTML/CSS/JavaScript (cho giao diện web theo dõi) |
| **Tài liệu & Chuẩn tham khảo** | Tài liệu kỹ thuật Wi-Fi CSI chính hãng của Espressif; bài báo *DensePose From WiFi* (Đại học Carnegie Mellon); bộ công cụ *ESP32-CSI-Tool* (Hernandez & Bulut, 2020); hệ thống đa điểm thu *Widar* (Qian et al., 2017); *Chụp cắt lớp vô tuyến – RTI* (Wilson & Patwari); thuật toán *Random Forest* (Breiman); thống kê té ngã của WHO (21/10/2026); nghiên cứu té ngã người cao tuổi (Tăng Thị Hảo et al., 2022); kho tham khảo *ruvnet/wifi-densepose* (RuView, MIT) |

---

## BẢNG CHÚ GIẢI NHANH CÁC THUẬT NGỮ CHUYÊN NGÀNH

> *Nhằm giúp Hội đồng giám khảo và bạn đọc thuộc nhiều lĩnh vực khác nhau dễ dàng theo dõi toàn bộ quá trình nghiên cứu, bảng dưới đây diễn giải ngắn gọn các thuật ngữ kỹ thuật cốt lõi được sử dụng xuyên suốt nhật ký.*

| Thuật ngữ trong nhật ký | Cách hiểu đơn giản, dễ hình dung |
| :--- | :--- |
| **Wi-Fi CSI** *(Thông tin trạng thái kênh truyền)* | Nếu vạch sóng Wi-Fi trên điện thoại chỉ cho biết sóng mạnh hay yếu chung chung, thì CSI đo chi tiết sự biến đổi độ mạnh và độ lệch pha trên **64 làn sóng nhỏ** (gọi là *sóng mang phụ*) cùng lúc. Khi có người đi lại hoặc té ngã, cơ thể làm phản xạ và cản sóng, tạo ra dấu hiệu biến động rất rõ trên 64 làn sóng này mà không cần quay phim hay chụp ảnh. |
| **RSSI** *(Chỉ số cường độ tín hiệu nhận được, đơn vị dBm)* | Con số đo độ mạnh của sóng Wi-Fi thu được tại từng mạch (giống vạch sóng điện thoại). Giá trị là số âm: càng gần 0 (như `-31 dBm`) thì sóng càng mạnh, càng nhỏ (như `-80 dBm`) thì sóng càng yếu. Nếu hiển thị `0 dBm` là dấu hiệu máy chủ đọc sai dữ liệu. |
| **Vi điều khiển ESP32-S3 & Firmware** | Mạch điện tử nhỏ gọn có sẵn Wi-Fi và 2 nhân xử lý độc lập (nhân 0 lo thu phát sóng, nhân 1 lo tính toán). **Firmware** là phần mềm điều khiển được nạp trực tiếp vào bên trong con chip của mạch. |
| **NVS** *(Vùng nhớ lưu cấu hình lâu dài)* | Phần bộ nhớ đặc biệt trên mạch ESP32-S3 dùng để cất các thông tin riêng của từng mạch như tên Wi-Fi, mật khẩu và số thứ tự mạch (`1, 2, 3`). Khi tắt điện hoặc cập nhật lại chương trình chính, dữ liệu trong NVS vẫn được giữ nguyên. |
| **Cơ chế chia lượt theo khe thời gian (TDM) & Đồng hồ chung (TSF)** | Khi có 3 mạch cùng gửi dữ liệu qua một mạng Wi-Fi, nếu gửi cùng lúc sẽ dễ chen lấn, đụng gói. **TDM** giống việc phân lượt cho 3 người nói chuyện qua bộ đàm theo đồng hồ chuẩn chung của bộ phát Wi-Fi (**TSF**), giữa mỗi lượt có khoảng nghỉ an toàn (`2 ms`) để không bao giờ nói chồng lên nhau. |
| **Cơ chế chống treo mạch (Watchdog)** | Giống "người canh giờ an toàn" tích hợp sẵn trong chip. Nếu một đoạn chương trình chạy mải miết không chịu nghỉ tối thiểu 1 nhịp đồng hồ của hệ điều hành, Watchdog sẽ hiểu nhầm mạch đang bị treo và tự động khởi động lại mạch. |
| **Lỗi tràn bộ nhớ tạm mạng (`sendto ENOMEM`)** | Xảy ra khi mạch gửi các gói tin đi quá dồn dập vượt quá sức chứa của ngăn xếp mạng bên trong chip, làm cạn vùng nhớ tạm dùng để xếp hàng chờ gửi dữ liệu. |
| **Giao thức UDP, WebSocket và HTTP** | Ba đường truyền thông tin của hệ thống: **UDP (cổng 5005)** gửi nhanh dữ liệu sóng từ 3 mạch về máy tính; **WebSocket (cổng 8765)** đẩy kết quả cập nhật liên tục từng phần mười giây từ máy tính lên trình duyệt; **HTTP (cổng 3000/8080)** mở trang web hiển thị cho người dùng xem. |
| **Bản đồ nhiễu loạn vô tuyến 2D (RTI)** | Chia mặt bằng căn phòng thành một lưới ô vuông `16×16` (giống bàn cờ). Khi người đứng ở khu vực nào, các đường sóng Wi-Fi nối giữa các mạch đi qua vùng đó biến động mạnh nhất, từ đó ước lượng được vị trí vùng mà không cần camera. |
| **Mô hình học máy Random Forest** | Thuật toán học máy hoạt động giống một "hội đồng gồm nhiều cây quyết định" cùng phân tích 40 đặc trưng sóng rồi tổng hợp phiếu để nhận diện phòng trống hay có 1 người và phân vùng ngữ cảnh (chưa thu đủ lớp 2–3 người và **không tham gia phát hiện té ngã**). |
| **Phỏng đoán sơ bộ (Heuristic) & Dáng khớp thật (Pose)** | **Heuristic** là cách đoán nhanh dựa trên vài quy tắc đơn giản (ví dụ thấy sóng rung mạnh thì đoán có người), còn **Pose** là xác định chính xác từng vị trí khớp tay chân. Việc phân biệt rõ hai khái niệm này giúp giao diện trung thực, không vẽ hình người giả khi chưa đủ dữ liệu. |
| **Giao diện thích ứng đa màn hình (Responsive)** | Thiết kế trang web tự sắp xếp lại bố cục trên nhiều cỡ màn hình hướng tới khung hẹp từ `320 px`; sau khi vá lỗi tràn mép phải ngày 07/12/2026, giao diện đã kiểm tra sạch ở bề rộng `520 px` trên trình duyệt máy tính (hiện chưa thử trên điện thoại cầm tay thật `320 px`). |

---

## BẢNG TỔNG HỢP TIẾN TRÌNH NGHIÊN CỨU THEO 3 GIAI ĐOẠN

| Giai đoạn | Thời gian | Nội dung trọng tâm theo khung nghiên cứu | Sản phẩm / Minh chứng đầu ra |
| :--- | :--- | :--- | :--- |
| **Giai đoạn 1:** Khảo sát, nghiên cứu ban đầu & Lên ý tưởng | 10/09/2026 – 02/10/2026 | Khảo sát 4 nhóm giải pháp hiện có và khoảng trống nghiên cứu; đánh giá phần cứng, ngôn ngữ, 6 hạn chế của bộ khung tham khảo RuView; chốt cấu trúc hệ thống SafeWave. | Bảng phân tích khoảng trống nghiên cứu; danh sách 6 hạn chế của mã nguồn tham khảo kèm ranh giới kế thừa/tự viết; bảng chốt phần cứng và công nghệ. |
| **Giai đoạn 2:** Xây dựng dự án (từ 1 mạch đến hệ 3 mạch mở rộng) | 03/10/2026 – 28/11/2026 | **Bước 2.1:** Thử nghiệm ban đầu với 1 mạch ESP32-S3 và máy chủ Rust.<br>**Bước 2.2:** Mở rộng 3 mạch, sửa lỗi Watchdog trên nhân phụ và tách mã số mạch trong NVS.<br>**Bước 2.3:** Sửa máy chủ nhận đa nguồn, làm lịch chia lượt TDM, xử lý nghẽn mạng và đổi chéo pin tìm lỗi sụt áp.<br>**Bước 2.4:** Làm giao diện *Realtime Focus*, sửa đọc RSSI, chuẩn hóa hiển thị và luồng cảnh báo té ngã.<br>**Bước 2.5:** Lọc nhiễu BSSID/AGC/Hampel–EMA, dựng bản đồ 2D RTI, xây khung thu mẫu kèm thuật toán Random Forest, hiệu chuẩn nền, 3 điểm neo không gian và cầu nối Telegram hai chiều. | Phép kiểm tra nhanh ngày 08/11 đạt **40/40 lần đọc** đủ 3 mạch trong 20,4 giây (theo cửa sổ 10 giây); máy chủ đọc đúng RSSI (`-31` đến `-51 dBm`); hoàn tất hiệu chuẩn nền (`5s + 10s`), 3 điểm neo không gian, giao diện *Realtime Focus*, cầu nối Telegram và sẵn sàng khung thu mẫu 2 giây cho Giai đoạn 3. |
| **Giai đoạn 3:** Thu đo thực tế, kiểm thử, tổng hợp sự cố & Hoàn thiện hồ sơ | 29/11/2026 – 07/12/2026 | Ghi 4 lượt vận động thô (29/11); thu 280 mẫu và huấn luyện Random Forest (30/11); kiểm thử 4 lớp, thử gửi Telegram thật (`10/10`), chạy `144` kiểm tra đơn vị phần mềm, sửa tràn CSS ở khung hẹp và tổng hợp 10 sự cố. | **Đường truyền (30/11):** khớp 3 mạch TB **89,4%** trên 280 mẫu sạch (ngưỡng lọc `≥ 50%`; loại **29/309 = 9,4%** toàn đợt và **21/65 = 32,3%** góc sau).<br>**Đi lại & ngã (29/11):** bộ dò nhiều giai đoạn giữ **0/545 khung** báo nhầm (`n = 1` lượt đi bộ 1 người) so với **28/54 gói** của bộ dò đơn giản trên bo (chưa tách được đóng góp số mạch khỏi thuật toán); bắt **1/2** lượt ngã trực tiếp; lượt 2 người đi bộ báo nhầm.<br>**Học máy & Telegram (30/11 & 07/12):** Random Forest đạt **78/78** có/không người, **73/78** phân vùng (trễ `9,4 µs`; đang tắt tự phân vùng); gửi **10/10** tin Telegram (`~1,1 s` truyền tin; tổng `~12,2 s` ở mức chờ `10 s`); kiểm lại UI không tràn ở `520 px` trình duyệt máy tính (chưa thử điện thoại thật); **8 giới hạn thực tế** & báo cáo đồng bộ (`Bao_cao_KHKT_Safewave_chinh_thuc.docx`). |

---

# GIAI ĐOẠN 1: KHẢO SÁT, NGHIÊN CỨU BAN ĐẦU VÀ LÊN Ý TƯỞNG
*(Từ ngày 10/09/2026 đến ngày 02/10/2026)*

## 1.1. Khảo sát các sản phẩm hiện có và xác định khoảng trống nghiên cứu

### Mốc ngày 10/09/2026 – 15/09/2026: Đặt vấn đề thực tiễn và khảo sát thị trường sản phẩm

Ở nhiều gia đình hiện nay, người cao tuổi hoặc người bệnh sống một mình thường đối mặt với nguy cơ té ngã đột ngột trong phòng ngủ hoặc nhà vệ sinh. Nếu không được phát hiện sớm, khoảng thời gian nằm bất động kéo dài có thể dẫn đến biến chứng nguy hiểm. Trước khi bắt tay vào thiết kế sản phẩm, tôi khảo sát 4 nhóm giải pháp giám sát trong nhà phổ biến hiện nay để trả lời rõ ba câu hỏi: *(1) Sản phẩm đã làm được gì? (2) Sản phẩm chưa làm được gì? (3) Còn khoảng trống nào để nghiên cứu?*

| Nhóm sản phẩm hiện có | Tính năng đang làm tốt | Điểm sản phẩm chưa làm được | Khoảng trống nghiên cứu đặt ra |
| :--- | :--- | :--- | :--- |
| **1. Camera AI trong nhà** *(Camera an ninh có chức năng cảnh báo ngã)* | Quan sát trực quan bằng hình ảnh; nhận diện tư thế rõ khi đủ sáng; gửi thông báo qua ứng dụng điện thoại. | Xâm phạm quyền riêng tư nên người cao tuổi ngại lắp trong phòng ngủ, nhà tắm; giảm tác dụng khi tắt đèn hoặc bị đồ đạc, chăn màn che khuất; tiềm ẩn nguy cơ lộ hình ảnh cá nhân trên mạng. | Cần giải pháp giám sát **hoàn toàn không dùng camera**, hoạt động được cả trong bóng tối và bảo vệ tuyệt đối sự riêng tư. |
| **2. Thiết bị đeo trên người** *(Đồng hồ thông minh, vòng tay hoặc dây chuyền báo SOS)* | Đo nhịp tim trực tiếp tốt; phát hiện va đập mạnh; sử dụng được cả khi ra ngoài trời. | Người lớn tuổi rất hay quên đeo vào ban đêm, thường tháo ra khi đi tắm (lúc dễ trượt ngã nhất) hoặc quên sạc pin định kỳ, dẫn đến lúc gặp nạn thì thiết bị không ở trên người. | Cần hệ thống **không cần đeo lên cơ thể**, tự động theo dõi liên tục trong phòng mà không làm phiền sinh hoạt hằng ngày. |
| **3. Cảm biến hồng ngoại (PIR) & Radar chuyên dụng (mmWave)** | Không ghi hình, không cần đeo, lắp đặt gọn gàng; riêng radar sóng ngắn chuyên dụng phát hiện được cả nhịp thở nhẹ. | Cảm biến hồng ngoại giá rẻ chỉ thấy chuyển động lớn, dễ bỏ sót người đang nằm bất động sau khi ngã. Radar chuyên dụng lại có giá thành khá cao (hàng triệu đồng mỗi phòng) và phần mềm đóng kín, khó tùy biến. | Cần tận dụng **sóng Wi-Fi sẵn có trong mọi gia đình** kết hợp vi điều khiển giá rẻ để giảm chi phí mà vẫn phát hiện được cả chuyển động lẫn trạng thái bất động. |
| **4. Hệ thống cảm biến Wi-Fi CSI đơn điểm & mô hình phòng thí nghiệm** *(Dùng máy tính gắn card mạng cũ Intel 5300 hoặc 1 mạch ESP32 đơn lẻ)* | Chứng minh được nguyên lý dùng biến động sóng Wi-Fi để phát hiện có người trong phòng không cần hình ảnh. | **Mô hình dùng máy tính/card mạng cũ:** cồng kềnh, linh kiện ngừng sản xuất, khó triển khai thực tế.<br>**Mô hình chỉ dùng 1 mạch ESP32:** phụ thuộc mạnh vào hướng đi của người dùng, dễ có điểm mù, không biết người đang ở khu vực nào và hay báo động nhầm khi có rung lắc cục bộ (như chạm bàn, đóng cửa mạnh). | **Khoảng trống cốt lõi:** Xây dựng mạng cảm biến **3 mạch ESP32-S3 phối hợp đồng bộ** theo hình tam giác trong phòng để quan sát từ nhiều góc, xác thực chéo giảm báo giả, phân vùng không gian và hiển thị trung thực cho người chăm sóc. |

Từ khảo sát trên, tôi xác định **ba khoảng trống nghiên cứu cụ thể** làm mục tiêu cho đề tài:

1. **Khoảng trống giữa quyền riêng tư và chi phí triển khai:** Thiếu giải pháp hoàn chỉnh vừa không quay hình, không bắt đeo thiết bị, vừa có chi phí linh kiện thấp phù hợp gia đình phổ thông.
2. **Khoảng trống kỹ thuật khi mở rộng từ 1 mạch lên mạng nhiều mạch Wi-Fi giá rẻ:** Các thử nghiệm phổ biến thường chỉ chạy trên 1 mạch trong điều kiện lý tưởng. Khi tăng lên 3 mạch cùng hoạt động thực tế trong một căn phòng, nảy sinh hàng loạt vấn đề phức tạp về trùng danh tính mạch, nghẽn đường truyền, treo mạch và sụt áp nguồn điện.
3. **Khoảng trống về tính trung thực khi hiển thị cho người không chuyên:** Nhiều giao diện trình diễn cố vẽ khung xương người hoặc luôn hiện đủ số cảm biến dựa trên phỏng đoán sơ bộ, dễ khiến người thân hiểu sai tình trạng an toàn thực tế; ngoài ra còn thiếu giao diện đơn giản, xem gọn trên điện thoại cỡ nhỏ kèm cảnh báo té ngã rõ ràng.

---

## 1.2. Khảo sát công nghệ hiện tại: Phần cứng, Ngôn ngữ, Thư viện và Đánh giá phản biện dự án mở

### Mốc ngày 15/09/2026 – 20/09/2026: Lựa chọn công nghệ nền và kiểm chứng phản biện mã nguồn tham khảo

Để biến ý tưởng thành sản phẩm chạy thật, tôi khảo sát các công nghệ hiện có theo ba khía cạnh: **phần cứng thu sóng**, **ngôn ngữ lập trình – thư viện**, và **đánh giá các dự án mã nguồn mở liên quan**.

#### a) So sánh các nền tảng phần cứng thu thông tin sóng Wi-Fi (CSI)

| Nền tảng phần cứng | Khả năng kỹ thuật | Đánh giá lựa chọn cho đề tài |
| :--- | :--- | :--- |
| **Card Wi-Fi Intel 5300 + máy tính Linux cũ** | Trích xuất 30 làn sóng phụ, đòi hỏi card mạng đời cũ đã ngừng sản xuất và hệ điều hành nhân cũ. | **Loại:** Quá cồng kềnh, khó mua linh kiện, không thể lắp 3 điểm gọn gàng trong phòng gia đình. |
| **Chip Broadcom (Nexmon) trên máy tính nhúng Raspberry Pi** | Thu được nhiều làn sóng nhưng phải vá sâu nhân hệ điều hành và chỉ tương thích một số đời mạch nhất định. | **Loại:** Chi phí cho 3 bộ Raspberry Pi khá cao, cài đặt phức tạp và khó bảo trì lâu dài. |
| **Bo mạch ESP32-S3 kèm bộ công cụ ESP-IDF v5.2 của hãng Espressif** | Được hãng hỗ trợ chính thức hàm lấy dữ liệu CSI trên **64 làn sóng phụ** (băng thông 20 MHz); có 2 nhân xử lý tách biệt thu sóng và tính toán; bộ nhớ đệm 8 MB, lưu trữ 16 MB, kích thước nhỏ và giá rẻ. | **Chọn làm phần cứng chính:** Phù hợp bố trí 3 mạch theo 3 góc phòng, tài liệu chính hãng rõ ràng, thuận tiện lập trình thời gian thực. |

#### b) Khảo sát ngôn ngữ lập trình và thư viện hỗ trợ

- **Ngôn ngữ C/C++ trên bộ công cụ ESP-IDF v5.2 (cho 3 mạch cảm biến):** Giúp làm việc trực tiếp với phần cứng thu Wi-Fi, kiểm soát chặt bộ nhớ, quản lý phân vùng lưu cài đặt NVS và lập lịch gửi gói tin chính xác tới từng phần nghìn giây.
- **Ngôn ngữ Rust so với Python (cho máy chủ xử lý trên máy tính):**
  - *Python* có ưu thế viết nhanh các công cụ phụ trợ như chương trình nạp cấu hình vào bộ nhớ mạch (`provision.py`), thử nghiệm nhanh đường truyền nhận nhiều mạch (`ws_server.py`) và viết bài kiểm thử tự động. Tuy nhiên, khi phải nhận dồn dập dữ liệu từ nhiều mạch cùng lúc, lọc nhiễu và phân tích liên tục 10 lần mỗi giây, Python dễ bị trễ nhịp.
  - *Rust* cho tốc độ xử lý gần ngang ngửa C/C++, không bị khựng bất ngờ do dọn rác bộ nhớ, rất an toàn về bộ nhớ và xử lý đồng thời tốt nhiều kết nối mạng (UDP, WebSocket, HTTP). Vì vậy tôi chọn **Rust làm máy chủ xử lý chính** và dùng **Python cho công cụ cài đặt, kiểm thử và cầu nối nhắn tin**.
- **HTML5, CSS3 và JavaScript thuần (cho giao diện web):** Không cần cài đặt thêm ứng dụng trên điện thoại, không phụ thuộc các bộ thư viện nặng hay phông chữ tải từ Internet; mở trình duyệt trong mạng Wi-Fi gia đình là xem được ngay và dễ tinh chỉnh gọn cho màn hình điện thoại nhỏ.

#### c) Đánh giá phản biện dự án mã nguồn mở tham khảo *(Phân định rõ phần kế thừa và phần tự nghiên cứu)*

Trong quá trình tìm đọc tài liệu, tôi tiếp cận bài báo *DensePose From WiFi* (Đại học Carnegie Mellon, 2023) và khảo sát các dự án mã nguồn mở ứng dụng ESP32-S3 cho cảm biến sóng Wi-Fi, đặc biệt là định dạng đóng gói dữ liệu CSI chuẩn mở (phần đầu gói 20 byte mang mã nhận diện `0xC5110001` cho khung sóng CSI và `0xC5110002` cho gói chỉ số sinh tồn biên) cùng bộ khung tham khảo *RuView / wifi-densepose-rs*.

Với tinh thần nghiên cứu độc lập, tôi không dùng nguyên trạng bộ mã tham khảo mà **đọc phân tích sâu và chạy thử nghiệm kiểm chứng** để đánh giá liệu nó có đáp ứng được bài toán mạng 3 mạch thực tế hay không. Kết quả kiểm chứng ban đầu phơi bày **6 hạn chế nghiêm trọng** của bộ khung tham khảo:

1. **Không phân biệt được nhiều mạch khi chạy thật:** Dù có phần đọc bộ nhớ cấu hình NVS, nhiều chỗ đóng gói dữ liệu trong chương trình mạch vẫn gắn cứng mã số mạch lúc biên dịch là `1`. Khi nạp lên 3 bo mạch, cả 3 cùng tự xưng là mạch số 1.
2. **Mạch bị treo và tự khởi động lại liên tục trên nhân xử lý thứ hai:** Thời gian nghỉ của vòng lặp tính toán đặt quá ngắn (`1 ms`), khi đổi sang nhịp hệ điều hành bị làm tròn về `0`, khiến bộ giám sát chống treo (Watchdog) liên tục ngắt mạch.
3. **Cơ chế chia lượt phát (TDM) mới dừng ở mức lưu thông số, chưa chạy thật:** Cấu hình lượt phát mới chỉ được ghi vào bộ nhớ mạch mà chưa thực sự điều khiển thời điểm gửi gói; các mạch vẫn đẩy dữ liệu trực tiếp ngay khi bắt được sóng Wi-Fi, làm đầy ứ bộ nhớ tạm mạng (`sendto ENOMEM`).
4. **Máy chủ Rust đọc lệch vị trí cường độ sóng (RSSI):** Mạch ghi chỉ số RSSI ở vị trí byte thứ 16 trong gói tin, nhưng máy chủ lại đọc nhầm sang vị trí khác, làm giao diện lúc nào cũng hiện `0 dBm`.
5. **Máy chủ thu thử nghiệm bằng Python chỉ giữ 1 khung cuối và tạo mạch giả:** Bộ thu gốc chỉ lưu dữ liệu của một nguồn gần nhất, dừng tìm mạch sớm sau lúc khởi động và tự hiển thị mạch ESP32 giả ngay cả khi chưa cắm thiết bị thật.
6. **Giao diện mặc định chưa phù hợp theo dõi an toàn thực tế:** Trang web cũ gọi phông chữ ngoài Internet gây lỗi tải `404` khi dùng trong mạng gia đình, tự mặc định hiện đủ `3/3` mạch, vẽ khung xương phỏng đoán khi chưa có dữ liệu khớp thật và bị vỡ bố cục trên màn hình điện thoại hẹp.

**Quyết định từ kết quả khảo sát:** Tôi chỉ kế thừa các thư viện tiêu chuẩn của nhà sản xuất (ESP-IDF, thư viện mạng Rust) và quy ước khung gói tin nhị phân cơ bản để tương thích giao tiếp tầng thấp. Toàn bộ quá trình sửa lỗi nền tảng, chuyển đổi sang mạng 3 mạch vận hành đồng bộ, xây dựng lịch chia lượt phát TDM thật, thiết kế thí nghiệm tách lỗi phần cứng, viết mới giao diện theo dõi *Realtime Focus* trung thực cũng như phát triển bộ hợp nhất đa mạch, học máy và cảnh báo Telegram đều do tôi tự nghiên cứu, thực nghiệm và hoàn thiện.

---

## 1.3. Lên ý tưởng, dựng khung tính năng dự án SafeWave và chốt công nghệ

### Mốc ngày 21/09/2026 – 02/10/2026: Hình thành ý tưởng SafeWave và lộ trình phát triển

Tôi đặt tên đề tài là **SafeWave** (*Làn sóng an toàn*) với mong muốn biến chính sóng Wi-Fi quen thuộc trong nhà thành lớp bảo vệ thầm lặng cho người cao tuổi mà vẫn giữ nguyên sự riêng tư.

#### Khung tính năng thiết kế theo hướng phát triển tăng dần (từ cốt lõi đến mở rộng)

1. **Chức năng cốt lõi (nền móng 1 mạch):** Thu được 64 làn sóng CSI ổn định từ 1 mạch ESP32-S3, gửi qua mạng Wi-Fi (UDP cổng 5005) về máy chủ Rust và hiển thị lên trình duyệt web nội bộ.
2. **Mở rộng mạng 3 mạch đồng bộ:** Tăng lên 3 mạch ESP32-S3 đặt theo hình tam giác; dùng chung một chương trình ứng dụng duy nhất nhưng phân biệt từng mạch bằng cài đặt riêng trong bộ nhớ NVS (`1, 2, 3`); lập lịch chia lượt phát TDM thật theo đồng hồ chung của bộ phát Wi-Fi để tránh đụng gói và hết lỗi tràn bộ nhớ tạm mạng.
3. **Giao diện theo dõi trực quan và trung thực (*Realtime Focus*):** Tự thiết kế màn hình theo dõi riêng hiển thị rõ số mạch đang thực sự hoạt động (`n/3`), sơ đồ tam giác 3 mạch kèm độ mạnh sóng RSSI đúng thực tế, phân tách hoàn toàn chế độ mô phỏng với phần cứng thật, không vẽ khung xương ảo, tích hợp cảnh báo `NGHI NGỜ TÉ NGÃ` có nút xác nhận `Đã kiểm tra` và thiết kế bố cục hướng tới màn hình nhỏ từ `320 px`.
4. **Mở rộng nâng cao hoàn thiện ứng dụng thực tiễn:** Lọc nhiễu sóng từ router nhà hàng xóm, dựng bản đồ nhiễu loạn 2 chiều (RTI), thu thập dữ liệu thực tế huấn luyện mô hình học máy Random Forest phân loại phòng trống/có người/khu vực phòng và gửi cảnh báo hai chiều qua Telegram cho người thân.

#### Bảng chốt công nghệ sử dụng cho dự án

| Thành phần hệ thống | Công nghệ quyết định | Lý do lựa chọn |
| :--- | :--- | :--- |
| **Cảm biến phần cứng** | 03 mạch ESP32-S3 (PSRAM 8 MB, Flash 16 MB) | Có API lấy CSI 64 làn sóng chính hãng, 2 nhân xử lý, nhỏ gọn và chi phí thấp. |
| **Phần mềm trên mạch** | C/C++ trên bộ công cụ ESP-IDF v5.2 | Kiểm soát chính xác thời gian gửi từng lượt TDM, tách riêng vùng nhớ chương trình và vùng nhớ cài đặt NVS. |
| **Máy chủ trung tâm** | Ngôn ngữ Rust (gói máy chủ thời gian thực) | Xử lý song song 3 luồng dữ liệu sóng cực nhanh (vài phần triệu giây), ổn định, không bị giật cục. |
| **Công cụ nạp & kiểm tra** | Python 3 (`provision.py`, `ws_server.py`), công cụ bắt gói mạng `tcpdump` | Dễ nạp lại tên Wi-Fi/số thứ tự mạch mà không cần biên dịch lại code; dễ kiểm tra gói tin thực tế trên mạng. |
| **Giao diện giám sát** | HTML5 / CSS3 / JavaScript thuần (`ui/live-focus.html`) | Tải tức thì không cần Internet, gọn nhẹ, hiển thị tốt trên cả máy tính lẫn điện thoại màn hình nhỏ. |

---

# GIAI ĐOẠN 2: XÂY DỰNG DỰ ÁN (TỪ TÍNH NĂNG CỐT LÕI ĐẾN MỞ RỘNG)
*(Từ ngày 03/10/2026 đến ngày 28/11/2026)*

> Dự án được xây dựng theo từng bước nhỏ từ dễ đến khó: làm chắc phần lõi với 1 mạch, chứng minh hạn chế thực tế để nâng lên 3 mạch, ổn định đường truyền phần cứng rồi mới thiết kế giao diện chuyên biệt và mở rộng thuật toán thông minh. Ở mỗi bước đều ghi lại rõ khó khăn thực tế và bài học kinh nghiệm rút ra.

---

## Bước 2.1: Dựng môi trường phát triển, xây dựng lõi với 1 mạch ESP32-S3 và chẩn đoán đường truyền
*(03/10/2026 – 29/10/2026; kiểm chứng thực tế trên 1 mạch hoàn tất ngày 16–17/11/2026)*

### Quá trình triển khai tính năng cốt lõi
1. **Thiết lập môi trường lập trình kết hợp Windows – Linux (WSL2):** Cài đặt môi trường Ubuntu trong Windows (WSL2), trình biên dịch Rust, bộ công cụ ESP-IDF v5.2 và tiện ích chuyển tiếp cổng USB (`usbipd-win`) để có thể cắm dây USB nạp chương trình và xem nhật ký trực tiếp từ mạch ESP32-S3. Đồng thời chỉnh lại cấu hình công cụ chạy nhanh trong trình soạn thảo VS Code (`.vscode/tasks.json`) để gọi đúng trình biên dịch Rust.
2. **Chia lại sơ đồ bộ nhớ trên mạch (`partitions_custom.csv`):** Chủ động tách riêng vùng nhớ lưu cài đặt cá nhân **NVS** (bắt đầu từ địa chỉ `0x9000`, dung lượng 24 KB) và vùng chứa **chương trình chính** (bắt đầu từ địa chỉ `0x10000`, dung lượng 2 MB). Cách chia này giúp về sau khi sửa lỗi chương trình, tôi chỉ cần nạp lại phần chương trình mà không làm xóa mất mật khẩu Wi-Fi hay số thứ tự của từng mạch.
3. **Khởi chạy máy chủ Rust và kiểm tra 3 cổng kết nối với 1 mạch ESP32-S3:** Xác nhận máy chủ hoạt động đồng thời trên 3 kênh:
   - Trang web điều khiển (HTTP): `127.0.0.1:3000`
   - Kênh đẩy dữ liệu trực tiếp lên web (WebSocket): `127.0.0.1:8765`
   - Cổng nhận gói tin sóng từ mạch gửi về (UDP): `0.0.0.0:5005`
4. **Dọn sạch lỗi tài nguyên trên giao diện cơ sở:** Xóa bỏ các đường dẫn tải phông chữ từ Internet trong tệp giao diện (`ui/style.css`) để trang web chạy hoàn toàn độc lập trong mạng gia đình, không còn báo lỗi thiếu tệp (`HTTP 404`).
5. **Kiểm tra gói tin thực tế trên mạng:** Sử dụng công cụ nghe lén gói mạng (`tcpdump`) trên cổng `5005` để kiểm tra dữ liệu thực tế từ 1 mạch ESP32-S3 gửi về máy chủ.

### Khó khăn gặp phải ở Bước 2.1
1. **Khởi động máy chủ báo lỗi sai tham số nguồn:** Khi gõ lệnh khởi chạy với tùy chọn `--source udp`, chương trình không chạy. Kiểm tra lại mã nguồn máy chủ mới rõ lệnh phải chạy từ đúng thư mục gốc dự án Rust và chỉ chấp nhận 4 giá trị hợp lệ là `auto`, `wifi`, `esp32` hoặc `simulate` — muốn nhận dữ liệu từ mạch phải dùng `--source esp32`.
2. **Lần đo mạng đầu tiên hoàn toàn không thấy gói tin nào:** Khi chạy `tcpdump` kiểm tra cổng `5005`, màn hình trống trơn, rất dễ tưởng nhầm mạch ESP32 bị hỏng hoặc chưa gửi dữ liệu.
3. **Phát hiện 2 sai lệch quan trọng ở tầng dữ liệu:** Kiểm tra sâu hơn cho thấy mạch ghi chỉ số độ mạnh sóng (RSSI) ở **vị trí byte thứ 16** trong gói tin nhưng máy chủ đang đọc sai chỗ; đồng thời chương trình mặc định có nguy cơ dùng chung một mã số mạch cố định cho mọi bo mạch.
4. **Hạn chế tự nhiên khi chỉ dùng 1 mạch ESP32-S3:** Thử nghiệm đi lại trong phòng với 1 mạch cho thấy tín hiệu thay đổi thất thường tùy hướng bước chân, không thể biết người đang đứng ở góc nào trong phòng, và chỉ cần vô tình chạm nhẹ vào bàn đặt mạch là tín hiệu rung mạnh gần giống cú ngã.

### Kinh nghiệm rút ra ở Bước 2.1
- **Không kết luận vội khi đo mạng không thấy gói tin:** Một lần đo cổng `5005` trống không đủ chứng minh mạch hỏng; luôn phải rà soát đồng thời 4 điểm: *địa chỉ IP đích cấu hình trong mạch, đúng cổng `5005`, đúng mạng Wi-Fi đang kết nối và địa chỉ IP thực của máy chủ*.
- **Khẳng định lý do phải mở rộng lên 3 mạch:** Thực nghiệm trên 1 mạch cho thấy bằng chứng thực tế rõ ràng nhất để nâng cấp thiết kế lên **mạng 3 mạch ESP32-S3** đặt tại 3 góc phòng, nhằm quan sát đa góc và loại trừ rung chấn cục bộ.

---

## Bước 2.2: Mở rộng phần cứng lên 3 mạch ESP32-S3, xử lý lỗi Watchdog và tách mã số mạch theo bộ nhớ NVS
*(Từ ngày 30/10/2026 đến ngày 05/11/2026)*

### Quá trình triển khai mở rộng lên 3 bo mạch
1. **Nhận dạng và đánh dấu cố định 3 bo mạch thực tế:** Đọc thông số chip và địa chỉ định danh phần cứng duy nhất (MAC) của từng mạch để quản lý chính xác trong suốt quá trình thí nghiệm:

| Tên gọi | Địa chỉ phần cứng (MAC) | Cấu hình kiểm tra được | Số thứ tự & lượt phát gán trong NVS |
| :--- | :--- | :--- | :--- |
| **Mạch 1** | `a0:85:e3:e2:ba:c8` | ESP32-S3 rev 0.2, RAM đệm 8 MB, Flash 16 MB | Mạch số `1`, lượt phát `0` |
| **Mạch 2** | `84:fc:e6:58:78:14` | ESP32-S3 rev 0.2, RAM đệm 8 MB, Flash 16 MB | Mạch số `2`, lượt phát `1` |
| **Mạch 3** | `f0:9e:9e:37:e8:50` | ESP32-S3 rev 0.2, RAM đệm 8 MB, Flash 16 MB | Mạch số `3`, lượt phát `2` |

2. **Sửa triệt để lỗi tự khởi động lại do Watchdog trên nhân xử lý phụ (CPU1):**
   - Trong tệp xử lý tại mạch (`edge_processing.c`), tôi sửa khoảng thời gian tạm nghỉ của vòng lặp từ cách viết cũ dễ bị làm tròn về `0` thành độ trễ bảo đảm **tối thiểu 1 nhịp đồng hồ của hệ điều hành**, giúp nhân CPU1 luôn có khoảng thở để hệ thống vận hành êm ái.
   - Biên dịch lại chương trình thành công và áp dụng quy trình **chỉ nạp lại đúng vùng ứng dụng (`0x10000`)** lần lượt cho Mạch 1, Mạch 2 và Mạch 3 — không đụng vào phần khởi động và giữ nguyên vẹn vùng nhớ cài đặt NVS.
   - Sau mỗi lần nạp, tôi cắm theo dõi dòng thông báo (serial) của từng mạch liên tục **ít nhất 20 giây** và xác nhận lỗi Watchdog không còn tái diễn.
3. **Sửa toàn bộ chương trình mạch để dùng số định danh đọc động từ bộ nhớ NVS:**
   - Chỉnh sửa đồng bộ trên 11 tệp mã nguồn chương trình mạch (gồm các phần khởi động chính, thu sóng CSI, xử lý biên, đọc NVS và cấu hình) để mọi gói tin phát đi đều lấy **mã số mạch thực tế đọc từ NVS khi bật điện**, bỏ hẳn việc gắn cứng số `1` lúc biên dịch.
   - Nạp bản cập nhật mới cho cả 3 mạch (vẫn bảo toàn NVS) và kiểm tra xác nhận: **Mạch 1 gửi đúng `node_id = 1`, Mạch 2 gửi đúng `node_id = 2`, Mạch 3 gửi đúng `node_id = 3`**.

### Khó khăn gặp phải ở Bước 2.2
1. **Lỗi 3 mạch trùng nhau thành 1 tên:** Dù đã cẩn thận nạp cài đặt riêng `1, 2, 3` vào bộ nhớ NVS của từng mạch, khi chạy thật cả 3 vẫn đồng loạt báo về là `node_id = 1` vì phần đóng gói gói tin vẫn dùng giá trị cố định lúc biên dịch.
2. **Mạch bị ngắt ngang và khởi động lại liên tục:** Nhân xử lý thứ hai bị cơ chế chống treo (Watchdog) báo lỗi và khởi động lại chip ngay khi bật tính năng phân tích tín hiệu tại biên.
3. **Tốn công cài đặt lại nếu nạp đè toàn bộ chip:** Nạp toàn bộ bộ nhớ mỗi lần sửa code sẽ xóa sạch tên Wi-Fi và mã số của cả 3 mạch.

### Kinh nghiệm rút ra ở Bước 2.2
- **Một bộ chương trình chung – nhiều cấu hình riêng:** Với hệ thống nhiều mạch giống nhau, cần biên dịch duy nhất một bản chương trình ứng dụng nạp ở `0x10000`, còn mọi thông tin cá nhân hóa (Wi-Fi, số mạch, lượt phát) phải đọc linh hoạt từ vùng nhớ `NVS (0x9000)`.
- **Kỷ luật kiểm chứng sau khi nạp:** Bất kỳ thay đổi nào ở vòng lặp xử lý trên vi điều khiển đa nhân đều phải bảo đảm có nhịp nghỉ hợp lệ và phải theo dõi chạy ổn định liên tục tối thiểu 20 giây trên từng mạch riêng lẻ trước khi ghép chạy chung.

---

## Bước 2.3: Nâng cấp máy chủ đa nguồn, xây dựng lịch chia lượt phát TDM thật, diệt lỗi nghẽn mạng và thí nghiệm đổi chéo pin
*(Từ ngày 06/11/2026 đến ngày 12/11/2026)*

### Quá trình triển khai đồng bộ mạng 3 mạch
1. **Nâng cấp máy chủ thu dữ liệu phân biệt đúng từng mạch (`v1/src/sensing/ws_server.py`):**
   - Sửa máy chủ từ chỗ chỉ nhớ 1 khung sóng cuối sang lưu riêng từng nguồn theo cặp **(Địa chỉ IP nguồn + Mã số mạch)**; trả về danh sách các mạch thực sự có tín hiệu trong cửa sổ thời gian; tự động ghi nhật ký khi phát hiện mạch mới kết nối; duy trì lắng nghe cổng UDP liên tục suốt quá trình chạy và **loại bỏ hoàn toàn việc tạo mạch ảo** khi chưa nhận dữ liệu thật.
   - Đồng bộ kiểu dữ liệu tương ứng cho phần giao diện di động (`ui/mobile/src/types/sensing.ts`) và viết thêm **bài kiểm thử tự động mô phỏng nhiều mạch gửi cùng lúc** (`v1/tests/unit/test_esp32_udp_collector.py`) để kiểm chứng logic thu nhận đa nguồn.
2. **Xây dựng bộ lập lịch chia lượt phát TDM thật và giới hạn nhịp gửi ổn định:**
   - Sửa phần thu phát trong `csi_collector.c` và `main.c`: thay vì cứ bắt được sóng Wi-Fi là lập tức gửi gói tin đi (rất dễ làm đầy bộ nhớ tạm mạng), mỗi mạch giờ chỉ **lưu giữ khung sóng mới nhất** vào vùng đệm an toàn.
   - Tạo một tác vụ gửi riêng hoạt động theo **lịch chia lượt TDM bám theo đồng hồ chung (TSF) của bộ phát Wi-Fi**: ban đầu chia mỗi lượt phát dài `50 ms`, có `2 ms` khoảng đệm an toàn ở ranh giới để các mạch không đụng nhau.
   - Quy định khoảng cách tối thiểu giữa hai lần gửi là **`100 ms`** (tối đa khoảng **10 gói mỗi giây – 10 Hz**), bỏ qua các khung đến quá dày khi chưa hết thời gian chờ. Cách làm này giải quyết tận gốc lỗi tràn bộ nhớ tạm mạng (`sendto ENOMEM`).
3. **Kiểm tra riêng lẻ từng mạch sau khi nạp chương trình chia lượt TDM mới:**
   - **Mạch 1:** gửi thành công **83 gói**, không có gói lỗi trong lượt đo kiểm.
   - **Mạch 2:** gửi thành công **262 gói** trong 1 phút đo riêng, không có lỗi.
   - **Mạch 3:** gửi thành công khoảng **366 gói** trong lượt đo riêng.
4. **Thí nghiệm đổi chéo nguồn pin tìm nguyên nhân mất tín hiệu bất thường:**
   - Khi bật cùng lúc cả 3 mạch, hệ thống xuất hiện lỗi rất khó chịu: có lúc chỉ nhận được Mạch 1 và 2, lúc mất Mạch 3, thậm chí có lúc chỉ thấy 1 mạch.
   - Thay vì sửa mò, tôi liệt kê **7 nguyên nhân có thể xảy ra** để kiểm tra lần lượt: *(1) gõ sai IP máy chủ, (2) sai chữ hoa/chữ thường tên Wi-Fi hoặc mật khẩu, (3) nạp nhầm mã số mạch, (4) nạp nhầm lượt phát TDM, (5) các mạch bắt nhầm sang bộ phát Wi-Fi khác nhau làm lệch đồng hồ TSF, (6) nghẽn bộ nhớ tạm mạng, và (7) pin dự phòng cấp nguồn bị yếu*.
   - Tôi tiến hành **thí nghiệm cô lập nguyên nhân bằng cách đổi chéo cục pin nguồn giữa Mạch 1 và Mạch 3**:
     - Khi lấy pin của Mạch 1 lắp sang Mạch 3 → **Mạch 3 lập tức chạy rất ổn định**.
     - Khi lấy pin của Mạch 3 lắp sang Mạch 1 → **Mạch 1 lập tức bị mất tín hiệu**.
   - Kết quả thí nghiệm khẳng định chắc chắn: **lỗi mất mạch đi theo cục pin bị yếu/sụt áp khi mạch phát sóng Wi-Fi**, hoàn toàn không phải lỗi chương trình hay lỗi bo mạch.
5. **Xác minh 3 mạch truyền đồng thời qua kiểm tra nhanh ngày 08/11/2026:** Sau khi thay bằng nguồn 5 V ổn định, chỉnh đồng nhất tên Wi-Fi (đúng chữ hoa/thường) và địa chỉ IP máy chủ (và chuyển hẳn sang máy chủ Rust thay nhánh thử nghiệm Python), tôi thực hiện phép đo kiểm chứng gồm **40 lần đọc bản tin liên tiếp trong 20,4 giây**: **cả 3 mạch đều xuất hiện đầy đủ 40/40 lần** theo quy tắc có gói trong 10 giây gần nhất với 3 địa chỉ IP riêng biệt:
   - Mạch 1: `192.168.110.19`
   - Mạch 2: `192.168.110.111`
   - Mạch 3: `192.168.110.34`
   *(Lưu ý: phép đo 40/40 chỉ chứng minh 3 mạch đang thông kết nối ở mức cửa sổ 10 giây; độ đồng bộ từng khung chặt hơn đạt trung bình `89,4%` được đo ở Giai đoạn 3 ngày 30/11/2026 trên các mẫu qua ngưỡng lọc 50%).*

### Khó khăn gặp phải ở Bước 2.3
1. **Lỗi tràn bộ nhớ tạm mạng (`sendto ENOMEM`):** Khi sóng Wi-Fi xung quanh đông đúc, mạch bắt khung CSI liên tục và gửi quá nhanh làm ngăn xếp mạng bị nghẽn cứng.
2. **Nhầm lẫn vì cấu hình TDM cũ chưa có bộ điều phối thật:** Tưởng rằng đã bật chia lượt TDM từ trước nhưng kiểm tra sâu mới thấy thông số chỉ mới được lưu trong bộ nhớ chứ chưa hề điều khiển thời điểm gửi.
3. **Lỗi nguồn điện âm thầm rất dễ đánh lừa:** Cục pin dự phòng yếu vẫn sáng đèn nguồn nên nhìn bằng mắt thường tưởng bình thường, nhưng ngay lúc chip Wi-Fi phát sóng (dòng điện tăng đột biến) thì bị tụt áp khiến mạch ngắt kết nối. Ngoài ra, tên Wi-Fi trên ESP32 phân biệt chặt chữ hoa và chữ thường.

### Kinh nghiệm rút ra ở Bước 2.3
- **Tách riêng khâu thu sóng và khâu gửi mạng:** Không bao giờ gửi dữ liệu trực tiếp bên trong hàm đón tín hiệu Wi-Fi; phải tách thành bộ đệm lưu khung mới nhất kết hợp giới hạn tốc độ khoảng 10 Hz để mạch chạy bền bỉ.
- **Sức mạnh của thí nghiệm đối chứng (hoán đổi chéo):** Khi gặp lỗi chập chờn trên hệ thống phần cứng nhiều mạch, phương pháp đổi chéo từng bộ phận (pin, dây cáp) giúp tách rạch ròi lỗi phần cứng khỏi lỗi phần mềm một cách khoa học và nhanh chóng.
- **Nguồn điện ổn định là yêu cầu sống còn:** Mạng cảm biến Wi-Fi bắt buộc dùng bộ nguồn 5 V ổn định, dây cáp ngắn chất lượng tốt thay vì pin dự phòng dễ tụt áp.

---

## Bước 2.4: Xây dựng giao diện Realtime Focus cho hệ 3 mạch, sửa hiển thị cường độ sóng và chuẩn hóa tính trung thực
*(Từ ngày 13/11/2026 đến ngày 20/11/2026)*

### Quá trình triển khai tầng máy chủ và giao diện theo dõi
1. **Sửa lỗi đọc độ mạnh sóng RSSI trên máy chủ Rust (`sensing-server/src/main.rs`):**
   - Chỉnh lại bộ giải mã gói tin đọc đúng vị trí **byte thứ 16** (chứa giá trị RSSI thực do mạch gửi lên), đồng thời viết thêm bài kiểm thử tự động để bảo đảm lỗi không lặp lại.
   - Sau khi sửa, giao diện không còn bị kẹt ở mức vô lý `0 dBm` nữa mà hiển thị chính xác độ mạnh sóng âm thực tế của từng mạch trong khoảng **`-31 dBm` đến `-51 dBm`**.
2. **Thiết kế mới hoàn toàn giao diện theo dõi tập trung *Realtime Focus* (`ui/live-focus.html`) và gắn lối mở ngay trên trang chính (`ui/index.html`):**
   - Bố trí gọn gàng các thông tin quan trọng nhất cho người theo dõi: thanh trạng thái máy chủ, số mạch đang kết nối (`n/3`), số người phát hiện, **sơ đồ bố trí tam giác 3 mạch ESP32-S3** (Mạch 1 ở góc trên, Mạch 2 ở góc trái, Mạch 3 ở góc phải) kèm chỉ số sóng RSSI từng mạch, khu vực, độ tin cậy, trạng thái té ngã và nút chuyển rõ ràng giữa **chế độ Mô phỏng** với **chế độ ESP32 thật**.
3. **Bảo đảm tính trung thực của mọi con số hiển thị trên màn hình:**
   - **Phản ánh đúng số mạch đang hoạt động (`n/3`):** Thay vì hiển thị cố định `3/3`, tôi đặt quy tắc một mạch chỉ được tính là "đang hoạt động" khi thực sự có gói tin gửi về trong **10 giây gần nhất**. Nếu một mạch bị ngắt nguồn quá 10 giây, màn hình tự động cập nhật giảm ngay để người dùng biết.
   - **Không vẽ hình giả hay đoán quá mức:** Khi kiểm tra lại luồng xử lý, tôi nhận thấy thuật toán cơ bản lúc này mới ước lượng hiện diện bằng quy tắc phỏng đoán (heuristic) chứ chưa có mô hình nhận diện khớp xương thật. Vì vậy tôi chỉnh giao diện hiển thị trung thực là **`1+`** (có từ một người trở lên) khi phát hiện hiện diện, **tắt hẳn việc vẽ khung xương giả**, ghi chú rõ sơ đồ tam giác là vị trí tham chiếu chưa hiệu chuẩn tọa độ chính xác đến từng centimet.
   - **Tách bạch dữ liệu mô phỏng với phần cứng thật:** Khi bật chế độ mô phỏng (chạy thử trên cổng web `8080`, kênh cập nhật `8765`), giao diện ghi rõ **`1 người mô phỏng`** và **`0/3 ESP32`** để tuyệt đối không nhầm lẫn với tín hiệu đo từ mạch thật.
4. **Hoàn thiện luồng cảnh báo `NGHI NGỜ TÉ NGÃ` thân thiện với người chăm sóc:**
   - Khi nhận tín hiệu nghi ngờ té ngã (`edge_vitals`), màn hình bật cảnh báo nổi bật **`NGHI NGỜ TÉ NGÃ`** và **giữ nguyên trên màn hình** cho đến khi người theo dõi chủ động bấm nút **`Đã kiểm tra`**.
   - Thiết kế cơ chế chống kêu lặp nhiều lần trong cùng một sự cố: cảnh báo chỉ kích hoạt lại khi trạng thái té ngã đã thực sự trở về bình thường rồi mới xảy ra một biến cố mới.
5. **Tối ưu hiển thị thích ứng đa màn hình (Responsive):**
   - Thiết kế bố cục giao diện cho máy tính, máy tính bảng và hướng tới điện thoại nhỏ từ `320 px`, kèm nút `Báo nhầm` (bản đầu thử nghiệm dùng bước tăng `+5%` và trần cao hơn; đến ngày 29/11/2026 sau lượt đi bộ 2 người báo nhầm đã chỉnh lại thành `+4%`, tức `× 1,04`, giữ trần tối đa `1,12x`, kèm `Hoàn tác` 12 giây và `Reset` về `1,00x`), xuất CSV/in PDF. *(Ghi chú trung thực: ở bản đầu vẫn bị tràn nhẹ mép phải ở khung hẹp; lỗi CSS này đã được vá ở Giai đoạn 3 và kiểm tra lại ở bề rộng `520 px` trên trình duyệt máy tính, chưa thử trên điện thoại thật `320 px`).*

### Khó khăn gặp phải ở Bước 2.4
1. **Cường độ sóng RSSI luôn đứng yên ở `0 dBm`:** Làm người dùng không đánh giá được mạch nào đang bị yếu sóng hay đặt quá xa bộ phát Wi-Fi.
2. **Giao diện mặc định dễ gây hiểu lầm:** Việc hiện sẵn `3/3` mạch hoặc vẽ khung xương mô phỏng ngay khi chưa có dữ liệu khớp thật là không trung thực đối với một sản phẩm giám sát an toàn.
3. **Phát hiện tình huống lệch giữa số mã mạch và số mạch vật lý:** Trong một lượt chạy thử với máy chủ nhận dữ liệu thật, tôi chỉ bật điện cho **2 bo mạch vật lý**, nhưng máy chủ vẫn thấy **3 mã số mạch khác nhau** (do tồn dư phiên hoặc nhầm cấu hình NVS). Điều này cho thấy nếu chỉ đếm số mã mạch mà không đối chiếu IP nguồn và cấu hình NVS thì có thể hiểu sai số mạch đang cắm điện.
4. **Vỡ bố cục trên khung hình hẹp:** Ở bản thiết kế đầu tiên, một số cụm điều khiển ở mép phải bị tràn ngang khi thu hẹp khung trình duyệt; vấn đề này được xử lý bằng CSS ở Giai đoạn 3 (đã kiểm lại tại `520 px`, vẫn cần thử trên điện thoại thật `320 px`).

### Kinh nghiệm rút ra ở Bước 2.4
- **Trung thực quan trọng hơn hình thức:** Trong ứng dụng theo dõi sức khỏe và an toàn, thà hiển thị khiêm tốn nhưng đúng sự thật (`1+`, `n/3` theo thời gian thực 10 giây, không vẽ khung xương giả) còn hơn tạo hiệu ứng đẹp mắt nhưng sai lệch thực tế.
- **Luôn đối chiếu hai chiều khi kiểm tra phần cứng:** Để biết chắc có bao nhiêu mạch vật lý đang chạy, cần kiểm tra đồng thời **địa chỉ IP nguồn** và **cấu hình NVS của từng mạch**, không chỉ nhìn vào danh sách mã số hiển thị.

---

## Bước 2.5: Lọc nhiễu sóng lân cận, Bản đồ 2D, Xây khung học máy Random Forest, Hiệu chuẩn và Cầu nối Telegram
*(Từ ngày 21/11/2026 đến ngày 28/11/2026)*

Sau khi nền tảng 3 mạch ESP32-S3, cơ chế chia lượt TDM và giao diện *Realtime Focus* đã vận hành thông suốt, tôi phát triển tiếp các khối thuật toán và tiện ích trước khi bước sang đợt đo đạc chính thức:

1. **Chống nhiễu ngay từ tầng mạch ESP32-S3:**
   - Bổ sung cơ chế **khóa đúng bộ phát Wi-Fi trong nhà** (theo địa chỉ MAC của bộ phát – BSSID lock) và **khóa độ dài khung sóng** (`64` sóng mang phụ) để loại bỏ sóng nhiễu từ các nhà hàng xóm xung quanh; đồng thời rút gọn mỗi lượt phát TDM xuống **`25 ms`** (chu kỳ 3 mạch chỉ còn `75 ms`, giữ khoảng đệm `2 ms`, trong khi chế độ 1 mạch đơn lẻ dùng giới hạn tối thiểu `70 ms`).
   - Trên nhân xử lý biên (`edge_processing.c`), bổ sung bộ lọc chặn các cú nhảy biên độ giả do chip tự điều chỉnh độ nhạy sóng (**AGC**) và tính tốc độ biến thiên pha theo khoảng thời gian thực tế giữa hai khung.
2. **Hợp nhất dữ liệu 3 mạch, dựng bản đồ 2D RTI và bộ dò ngã nhiều giai đoạn (`multinode.rs`, `adaptive_fall.rs`):**
   - Gom tín hiệu 3 mạch về nhịp chuẩn `10 lần/giây` (`SYNC_GRID_DT_MS = 100 ms`), đưa qua chuỗi làm sạch nhiễu ba lớp (lọc điểm bất thường Hampel → làm mượt trung bình động EMA → chuẩn hóa riêng theo từng mạch).
   - Xây dựng **bản đồ nhiễu loạn vô tuyến 2D (lưới `16×16` ô)** đặt 3 mạch theo hình tam giác tại 3 khu vực (*Khu bàn máy*, *Trung tâm phòng* và *Khu phía sau*; chưa đo kích thước phòng bằng thước và chưa hiệu chuẩn tọa độ từng centimet).
   - Thiết kế bộ phát hiện té ngã nhiều giai đoạn yêu cầu đồng thời **va chạm mạnh + cú sốc pha sóng + bất động sau va chạm + xác nhận chéo từ nhiều mạch**, kèm bộ đếm nhịp bước để giảm báo nhầm lúc đi bộ và giai đoạn tự phục hồi (sau bật `≥ 8 s`, tự tắt nếu đủ `20` khung vận động hoặc `≥ 80` khung phòng trống sau mốc `15 s`). Nhân độ tin cậy theo số mạch trực tuyến (`3/3 = 1,00`; `2/3 = 0,78`; `1/3 = 0,58`).
3. **Xây dựng khung thu mẫu đồng bộ và thuật toán học máy Random Forest (`stage3_ml.rs`):**
   - Hoàn thiện bộ cắt cửa sổ 2 giây (`[20, 3, 64]`, trượt mỗi `0,3 giây`, chồng lấp `1,7 giây` = `85%`, yêu cầu tỷ lệ khớp khung `≥ 50%`) và bộ trích xuất 40 đặc trưng sóng cho hai mô hình **Random Forest** (`64` cây quyết định) để chuẩn bị thu dữ liệu thực tế và huấn luyện ở đầu Giai đoạn 3 (lưu ý mô hình chỉ làm nhiệm vụ nhận diện có/không có người và phân vùng ngữ cảnh, **không tham gia phát hiện té ngã**).
4. **Hoàn thiện Hiệu chuẩn nền, 3 điểm Neo không gian, cầu nối Telegram hai chiều (`26/11` và `28/11/2026`) và thử nghiệm nhịp sinh tồn:**
   - **Hiệu chuẩn nền phòng trống (`calibration.rs`):** đếm ngược `5 giây` để người dùng rời phòng, tự đo nền tĩnh `10 giây` rồi đặt hệ số ngưỡng về `1,00x`.
   - **3 điểm Neo không gian:** lưu "dấu vân tay sóng" khi đứng ở 3 góc gần 3 mạch (mốc đầu học `5 giây`, hai mốc sau có `4 giây` di chuyển + `5 giây` học) hỗ trợ cùng lưới 2D RTI phân vùng.
   - **Cảnh báo khẩn cấp hai chiều qua Telegram (`telegram.rs`, `scripts/telegram_alert.py`):** giữ đồng hồ đếm ngược `10`, `20` hoặc `30 giây` trước khi nhắn tin kèm nút **`✅ Đã kiểm tra`** cho người thân tắt còi từ xa (kênh SMS mới dừng ở lưu cài đặt trên UI, chưa cấu hình cổng gửi thật).
   - **Tầng lọc thử nghiệm nhịp thở/tim (`0,1–0,5 Hz` và `0,8–2,0 Hz`):** chọn giá trị tin cậy nhất từ 3 mạch kết hợp lọc nhảy vọt, trung bình cắt đuôi và EMA vùng trễ (chưa đối chiếu kiểm chứng với thiết bị y tế chuẩn).

### Khó khăn & Kinh nghiệm ở Bước 2.5
- **Khó khăn:** Đợt cài đặt và thử tính năng trên thiết bị diễn ra ngắn nên phải tách rõ khâu hoàn thiện phần mềm (đến `28/11`) với đợt đo vận động, thu 280 mẫu học máy (`29–30/11`) và đợt kiểm thử đầu tháng 12 ở Giai đoạn 3.
- **Kinh nghiệm:** Luôn lưu riêng bộ hiệu chuẩn nền, 3 điểm neo không gian và cấu hình Telegram tách khỏi mã chương trình, đồng thời ghi chép trung thực ranh giới của mỗi tính năng đang là thử nghiệm (nhịp thở/tim, SMS) thay vì mặc định coi như đã hoàn chỉnh.

---

# GIAI ĐOẠN 3: THU ĐO THỰC TẾ, KIỂM THỬ, TỔNG HỢP SỰ CỐ VÀ HOÀN THIỆN HỒ SƠ
*(Từ ngày 29/11/2026 đến ngày 07/12/2026)*

## Mốc ngày 29/11/2026 – 30/11/2026: Thu dữ liệu vận động thô, thu 280 mẫu thực tế và huấn luyện Random Forest

### 1. Ngày 29/11/2026: Ghi 4 lượt vận động thực tế tại phòng riêng
Tôi trực tiếp tự thử trong phòng riêng 4 lượt ghi chuỗi thời gian thô (tự ngã một mình, không có người đỡ và không dùng đệm bảo vệ):
1. **Lượt ngã 1 (`train_fall_1795929794.jsonl`, `545` dòng ghi, `17,60 s`):** Hệ thống ghi nhận va chạm đột ngột ở giây `4,88` và chuyển sang cảnh báo `NGHI NGỜ TÉ NGÃ` ở giây `6,00` (độ tin cậy `72%`, ở hệ số ngưỡng cũ `1,1025x = 1,05²` của phiên bản trước khi khóa trần `1,12x`).
2. **Lượt ngã 2 (`train_fall_1795963121.jsonl`, `373` dòng ghi, `11,41 s`):** Hệ thống bắt được va chạm ở giây `5,85` nhưng đến giây `6,71` lại **trở về bình thường** do nhận định không đủ giai đoạn bất động sau ngã, nên **không kích hoạt cảnh báo lúc ghi trực tiếp** (tức kết quả ghi trực tiếp đúng `1/2` lượt ngã). Sau đó tôi đưa chuỗi sóng này vào bài kiểm tra hồi quy trong mã nguồn máy chủ để chỉnh ngưỡng bất động/EMA; sau khi chỉnh thì máy bắt được dạng sóng này, nhưng đó là tinh chỉnh trên chính dữ liệu đã đo nên không còn là phép kiểm thử độc lập.
3. **Lượt đi bộ 1 người (`train_walking_1p_1795927435.jsonl`, `599` dòng ghi, `19,13 s`):** Tệp ghi gồm `545` bản ghi tổng hợp của máy chủ (tốc độ ~`28,5 bản ghi/giây` do bản máy chủ ngày `29/11` ghi đồng thời cả sự kiện nhận gói CSI đến lẫn nhịp định kỳ `10 Hz`, trước khi bản hoàn thiện `30/11` chuẩn hóa cố định về `10 nhịp/giây`) đan xen `54` gói tự tính gửi từ 3 bo mạch. Trong lượt thử này (`n = 1` lượt), bộ dò nhiều giai đoạn trên máy tính giữ bình thường trọn **`545/545` bản ghi (`0` báo động giả)**, trong lúc bộ dò ngưỡng đơn giản chạy riêng trên từng bo báo động giả **`28/54` gói** (`51,9%`). Do hai bên khác thuật toán và khác đơn vị, kết quả chỉ cho thấy bộ dò nhiều giai đoạn ít báo nhầm hơn ở lượt thử này, chưa tách được đóng góp riêng của số mạch khỏi thuật toán.
4. **Lượt đi bộ 2 người (`train_walking_2p_1795930272.jsonl`, `469` dòng ghi, `15,08 s`):** Bị kích hoạt cảnh báo giả ngay từ đầu lượt đo (độ tin cậy `99%` từ 2 mạch, ở hệ số cũ `1,22x`), cho thấy chuyển động cùng lúc của 2 người vẫn gây báo động giả. Từ đó tôi điều chỉnh nút `Báo nhầm` sang bước tăng `+4%` (`× 1,04`) và khóa trần tối đa `1,12x` (`+12%`). *(Ghi chú: các hệ số `1,05x`, `1,1025x = 1,05²`, `1,22x`, `1,2544x = 1,12²` trong tệp `29/11` xuất hiện từ bước nhảy cũ `+5%`/`+12%` trước khi khóa trần).*

### 2. Ngày 30/11/2026 (`23:33–23:53`): Thu 280 mẫu học máy và huấn luyện mô hình Random Forest
- **Thu thập dữ liệu và tỷ lệ loại mẫu dưới ngưỡng lọc:** Trong `10` phiên đo nối tiếp từ `23:33:50` đến `23:39:40` (cùng phòng, cùng một người thử, cửa sổ `2 giây` trượt mỗi `0,3 giây` — chồng lấp `1,7 giây` tức `85%`), tổng số cửa sổ chờ thu trong khoảng đo là `309`, nhưng máy tính loại **`29/309` cửa sổ (`9,4%`)** do thiếu gói dưới ngưỡng lọc khớp khung `50%`, giữ lại **`280` mẫu sạch** (`data/stage3_dataset/samples.jsonl`): tách theo lượt ghi thành **`202` mẫu học** (`65` phòng trống, `51` khu bàn máy, `86` khu phía sau) và **`78` mẫu kiểm tra** (`34` phòng trống, `44` khu phía sau). Riêng hai lượt kiểm tra góc sau mất kết nối giữa chừng (lượt 1 đứt `5,7 giây` làm loại `18/34`; lượt 2 đứt `1,2 giây` làm loại `3/31`) nên mất **`21/65` cửa sổ (`32,3%`)**. Hai nhãn *Khu bàn máy* và *Trung tâm phòng* chưa có trong tập kiểm tra.
- **Kết quả huấn luyện (`stage3-rf-zone-v2`, `23:53:19`) trên 280 mẫu qua lọc:** Tỷ lệ khớp khung 3 mạch đạt trung bình **`89,4%`** (dao động `50%–100%`, trong đó `50%` là ngưỡng lọc của bộ thu chứ không phải đáy đo thô). Trên `78` mẫu kiểm tra sạch sau lọc, mô hình **nhận diện phòng trống / có 1 người đạt `100,0%` (`78/78`)** và **phân loại khu vực đạt `93,6%` (`73/78`)** (`34/34` phòng trống, `39/44` khu phía sau, `5` mẫu nhầm sang khu bàn máy), tốc độ suy luận **`10,8 µs`** (tập học) và **`9,4 µs`** (tập kiểm tra). Lưu ý: **Random Forest không tham gia phát hiện té ngã**; tập kiểm tra chồng lấp `85%` cùng phòng, cùng người nên chưa chứng minh khả năng tổng quát sang điều kiện mới, và chế độ tự chuyển vùng hiện đang tạm khóa.

---

## 3.1. Quy trình kiểm tra, kiểm thử toàn diện sản phẩm (4 lớp kiểm chứng)
*(Thực hiện và rà soát từ 01/12/2026 đến 07/12/2026)*

Để đánh giá khách quan trước khi hoàn thiện hồ sơ dự thi, tôi tiến hành kiểm thử toàn bộ sản phẩm trên 4 lớp:

### Lớp 1: Kiểm thử biên dịch và nạp chương trình trên 3 mạch ESP32-S3
- Biên dịch chương trình ESP-IDF thành công qua nhiều vòng sửa lỗi (ghi nhận có một vài cảnh báo nhỏ ở phần mô-đun mở rộng không dùng tới, không ảnh hưởng tới luồng cảm biến chính).
- Nạp riêng phần ứng dụng tại địa chỉ `0x10000` cho cả 3 mạch kèm kiểm tra mã đối chiếu (hash) khớp 100%, xác nhận không làm mất cấu hình Wi-Fi và mã số mạch trong vùng nhớ NVS (`0x9000`).
- Chuẩn hóa và khắc phục hai lỗi thao tác môi trường trên Windows/WSL2: chạy lệnh chia sẻ thiết bị USB với quyền quản trị (`usbipd bind`) trước khi gắn vào Linux để hết lỗi không nhận cổng; đóng chương trình theo dõi cổng nối tiếp (`miniterm`) đang chiếm cổng và giữ nút `BOOT` đúng lúc để hết lỗi nạp cấu hình NVS (`exit status 2`).

### Lớp 2: Kiểm thử đường truyền 3 mạch và xử lý xung đột cổng mạng
- Khắc phục lỗi báo bận cổng `5005` (`Address already in use`) khi khởi chạy lại máy chủ bằng cách kiểm tra và tắt sạch tiến trình máy chủ cũ trước khi mở phiên mới.
- Xác nhận bằng số liệu đo thực tế: ngày `08/11` đạt **40/40 lần đọc đủ 3 địa chỉ IP** trong `20,4 giây` (theo quy tắc cửa sổ `10 giây`); ngày `30/11` trên **280 mẫu qua ngưỡng lọc 50%** đạt tỷ lệ khớp khung 3 mạch trung bình **`89,4%`** (dao động `50%–100%`, kèm ghi nhận đã loại `29/309 = 9,4%` cửa sổ toàn đợt và `21/65 = 32,3%` ở hai lượt kiểm tra góc sau).
- Ghi nhận thực tế rằng khi thay bằng nguồn kém hoặc khác mạng Wi-Fi vẫn có thể bị thiếu mạch, qua đó chốt yêu cầu vận hành cố định là dùng nguồn 5 V ổn định và chung một bộ phát Wi-Fi.

### Lớp 3: Kiểm thử Giao diện *Realtime Focus*, Telegram và kiểm tra tự động mã nguồn
- **Chế độ mô phỏng (web `8080`, WebSocket `8765`):** Trang kiểm tra sức khỏe (`/health`) báo ổn định, giao diện hiển thị rõ `1 người mô phỏng` và `0/3 ESP32`, không gây nhầm lẫn với phần cứng.
- **Chế độ phần cứng ESP32 thật (`3000`/`8080`, `8765`, `5005`):** Xác nhận nhận dữ liệu trực tiếp từ mạch, chỉ số RSSI hiển thị đúng dải âm (`-31` đến `-51 dBm`), trạng thái mạch cập nhật chuẩn theo cửa sổ `10 giây`.
- **Kiểm tra hiển thị khung hẹp & đo thật cảnh báo Telegram (`07/12/2026`):**
  - Ở bản đầu tiên, giao diện vẫn tràn nhẹ mép phải khi thu hẹp bề rộng; tôi đã sửa CSS (`ui/live-focus.html`) và kiểm tra lại hết tràn ngang trên trình duyệt máy tính ở bề rộng **`520 px`** (giới hạn nhỏ nhất của cửa sổ trình duyệt máy tính; **chưa kiểm tra trực tiếp trên điện thoại cầm tay thật `320 px`**).
  - Đo trực tiếp **`10/10` lần gửi tin nhắn Telegram thật** qua Bot API: khâu truyền tin mất trung bình **`~1,1 giây`** (`0,86–1,69 s`). Tính cộng dồn thêm `1,12 giây` xác nhận va chạm (như ở Lượt ngã 1) và mức đếm ngược ngắn nhất `10 giây` chờ người ở nhà tắt còi, tổng thời gian từ lúc va chạm tới khi tin rời máy đạt **khoảng `12,2 giây`**. Nút `Đã kiểm tra` hoạt động hai chiều trên cả web và Telegram.
- **Kiểm tra đơn vị tự động trên mã nguồn phần mềm (tách khỏi thí nghiệm phần cứng):** Chạy toàn bộ **`144` bài kiểm tra đơn vị tự động** trên Rust (`65` bài giải mã gói & chia sẻ ngưỡng, `61` bài logic phát hiện ngã, `18` bài ước lượng nhịp sinh tồn trên dữ liệu giả lập) cùng `10/10` chu kỳ nút `Báo nhầm` (`+4%`, trần `1,12x`), `Hoàn tác` (`12 giây`) và `Reset` (`1,00x`). Đây là kiểm tra logic lập trình, **không phải bằng chứng đo trên người thật**.

### Lớp 4: Kiểm thử đối chiếu các tình huống sinh hoạt thường ngày và té ngã
- **Đi bộ 1 người (`29/11`, `n = 1` lượt, `545` khung + `54` gói bo = `599` dòng):** Bộ dò nhiều giai đoạn trên máy chủ giữ **`0/545` khung báo nhầm**, ít hơn mức **`28/54` gói** của bộ dò đơn giản trên bo (chưa tách được đóng góp riêng của số mạch khỏi khác biệt thuật toán và đơn vị).
- **Chạm tay hoặc rung nhẹ gần 1 mạch:** Chỉ 1 mạch dao động mạnh trong khi 2 mạch còn lại yên tĩnh → không đủ điều kiện xác thực chéo nên không bật cảnh báo giả.
- **Té ngã & đi bộ 2 người (`29/11`):** Phát hiện trực tiếp `1/2` lượt tự ngã ngắn (lượt 2 chưa đủ bất động lúc đo nên trở về bình thường ở giây `6,71` và sau đó được đưa vào kiểm tra hồi quy để chỉnh ngưỡng); lượt đi bộ 2 người (`469` dòng) bị báo nhầm `99%` ở ngưỡng thử nghiệm cũ `1,22x`.

---

## 3.2. Bảng tổng hợp các sự cố kỹ thuật, nguyên nhân gốc và giải pháp khắc phục

| STT | Hiện tượng / Lỗi gặp phải | Nguyên nhân gốc xác định được | Giải pháp đã áp dụng và kết quả kiểm chứng |
| :-: | :--- | :--- | :--- |
| 1 | Khởi chạy máy chủ bằng `--source udp` báo lỗi | Máy chủ Rust chỉ nhận `auto`, `wifi`, `esp32`, `simulate` và phải chạy đúng thư mục dự án. | Đổi sang `--source esp32`, lưu sẵn cấu hình lệnh chuẩn trong VS Code. |
| 2 | Trang web báo lỗi thiếu tệp (`HTTP 404`) khi mở nội bộ | Tệp giao diện cũ gọi phông chữ ngoài Internet. | Xóa tham chiếu phông chữ ngoài; trang tải sạch trong mạng gia đình. |
| 3 | Cường độ sóng RSSI luôn hiển thị `0 dBm` | Mạch ghi RSSI ở byte thứ 16 nhưng máy chủ đọc nhầm vị trí khác. | Sửa bộ đọc gói tin trên máy chủ Rust đọc đúng byte 16 + thêm bài kiểm thử; RSSI hiển thị đúng `-31` đến `-51 dBm`. |
| 4 | Mạch tự khởi động lại liên tục, báo lỗi Watchdog trên CPU1 | Vòng lặp tính toán trên nhân CPU đa dụng thứ hai (CPU1) đặt thời gian nghỉ quá ngắn (bị làm tròn thành `0`), khiến cơ chế chống treo tưởng mạch bị đơ. | Sửa khoảng nghỉ tối thiểu 1 nhịp hệ điều hành, nạp riêng vùng ứng dụng `0x10000`; trong 20 giây theo dõi nối tiếp mỗi mạch không thấy Watchdog tái diễn. |
| 5 | Cả 3 bo mạch cùng báo về là mạch số `1` | Phần đóng gói gói tin vẫn lấy số `1` gắn cứng lúc biên dịch thay vì đọc từ bộ nhớ cấu hình NVS. | Sửa đồng bộ phần mềm nhúng đọc mã số động từ NVS; 3 mạch phát chính xác `1, 2, 3`. |
| 6 | Tràn bộ nhớ tạm mạng (`sendto ENOMEM`) và đụng gói khi bật 3 mạch | Gửi gói tin trực tiếp quá nhanh ngay lúc đón sóng Wi-Fi; tính năng chia lượt TDM cũ chưa có bộ lập lịch chạy thật. | Tự xây tác vụ chia lượt TDM bám đồng hồ bộ phát Wi-Fi (50 ms, sau rút 25 ms/mạch, chu kỳ 75 ms, khoảng đệm 2 ms), tách đệm khung mới nhất. |
| 7 | Bật cùng lúc 3 mạch nhưng hay rớt ngẫu nhiên 1–2 mạch | Thí nghiệm đổi chéo pin giữa Mạch 1 và Mạch 3 chứng minh cục pin yếu bị sụt áp khi phát Wi-Fi; kèm sai hoa/thường tên Wi-Fi. | Thay nguồn 5 V ổn định, đồng bộ tên Wi-Fi và IP máy chủ; kiểm tra nhanh ngày 08/11 đạt **40/40 lần đọc** trong `20,4 giây`, tỷ lệ khớp khung ngày 30/11 đạt TB **`89,4%`** (sau ngưỡng lọc `50%`). |
| 8 | Lỗi nạp cấu hình NVS (`exit status 2`) và lỗi USB không nhận trên WSL2 | Chưa chia sẻ cổng USB bằng quyền quản trị; cổng nạp đang bị chương trình xem nhật ký chiếm giữ hoặc chưa bấm giữ nút `BOOT`. | Chạy đúng quy trình `usbipd bind` → `attach`, tắt chương trình chiếm cổng, giữ nút `BOOT` khi nạp và bấm `RST` sau khi xong. |
| 9 | Máy chủ báo bận cổng `5005` (`Address already in use`) | Phiên chạy máy chủ trước đó chưa tắt hẳn vẫn giữ cổng nhận dữ liệu. | Kiểm tra và dừng sạch tiến trình đang chiếm cổng `5005` trước khi khởi động phiên mới. |
| 10 | Giao diện tự hiện `3/3` mạch, vẽ khung xương giả và tràn màn hình nhỏ | Logic cũ không kiểm tra thời gian mất kết nối, phóng đại kết quả phỏng đoán và CSS bị tràn mép phải ở khung hẹp. | Xây mới `ui/live-focus.html`: chỉ tính mạch có gói trong 10 giây (`n/3`), bỏ khung xương giả; sửa CSS tràn mép phải ngày `07/12/2026` và kiểm lại sạch ở `520 px` trên trình duyệt máy tính (chưa thử điện thoại thật `320 px`). |

---

## 3.3. Đánh giá trung thực các giới hạn hiện tại và hướng phát triển tiếp theo

Với tinh thần khoa học khách quan, tôi tự tổng kết rõ **8 giới hạn thực tế** hiện tại của sản phẩm để làm định hướng hoàn thiện tiếp theo:

1. **Chưa đủ số lần thử té ngã để kết luận thống kê:** Tôi mới tự thử `2` lượt té ngã ngắn một mình (phát hiện trực tiếp `1/2`, không có đệm bảo vệ hay người hỗ trợ) cùng `2` lượt đi bộ (`1` lượt `2` người bị báo nhầm). Cần thử thêm tối thiểu `10–20` lượt ngã có đệm lót an toàn và chạy dài ngày để đo chính xác tỷ lệ phát hiện đúng và báo nhầm.
2. **Dữ liệu học máy thiếu lớp, tỷ lệ loại mẫu còn cao và chồng lấp kiểm tra:** Tập `280` mẫu mới chỉ có `0–1 người` và `3` nhãn (*phòng trống*, *khu bàn máy*, *khu phía sau*), thiếu `2–3 người` và *Trung tâm phòng* (nên tự phân vùng đang tắt). Quá trình thu phải loại **`29/309` cửa sổ (`9,4%`)** toàn đợt và **`21/65` (`32,3%`)** ở hai lượt kiểm tra góc sau dưới ngưỡng lọc `50%`; hơn nữa `78` mẫu kiểm tra chồng lấp `85%` trong cùng phòng, cùng người thử nên chưa kiểm chứng khả năng tổng quát sang phòng mới hay người khác.
3. **Chưa đo kích thước phòng bằng thước và chưa định vị tọa độ chính xác:** Sơ đồ tam giác và lưới 2D RTI mới ước lượng khu vực tương đối, chưa có số đo thước thực tế của căn phòng và chưa đối chiếu sai số vị trí theo centimet hay dựng khung xương 3D như camera.
4. **Nhịp thở và nhịp tim mới là thử nghiệm:** Các chỉ số tách từ dải tần thấp (`0,1–0,5 Hz` và `0,8–2,0 Hz`) khi ngồi/nằm yên chưa được kiểm chứng đối chiếu với thiết bị đo y tế chuẩn (như máy SpO2 hay đồng hồ đo nhịp tim).
5. **Kênh SMS chưa cấu hình:** Giao diện mới có phần chọn SMS và lưu số điện thoại, chưa kết nối với dịch vụ gửi tin nhắn SMS thật.
6. **Phụ thuộc hạ tầng Wi-Fi và nguồn điện:** Cơ chế chia lượt TDM đòi hỏi cả `3` mạch bắt cùng một bộ phát Wi-Fi `2,4 GHz` và dùng nguồn `5 V` ổn định; khi kiểm tra phần cứng vẫn cần đối chiếu cặp địa chỉ IP và cấu hình NVS thay vì chỉ nhìn số mã mạch.
7. **Chưa thử chạy bền bỉ dài ngày và chưa đóng gói hộp bảo vệ:** Các phép đo phần cứng mới thực hiện theo từng phiên ngắn; bước tiếp theo cần chạy thử liên tục `24–72 giờ`, làm vỏ hộp bảo vệ cho `3` mạch và làm trang cấu hình Wi-Fi trên trình duyệt cho người dùng phổ thông.
8. **Chưa kiểm tra trực tiếp trên màn hình điện thoại thật (`320 px`):** Sau khi sửa lỗi CSS tràn mép phải ngày `07/12/2026`, giao diện đã kiểm tra sạch ở bề rộng `520 px` (giới hạn nhỏ nhất của cửa sổ trình duyệt máy tính), nhưng vẫn cần thử thực tế trên điện thoại cầm tay nhỏ và kiểm định thêm `18` hàm ước lượng nhịp sinh tồn trên người thật.

---

## 3.4. Công tác tổng hợp tài liệu và viết báo cáo khoa học kỹ thuật
*(Từ ngày 03/12/2026 đến ngày 07/12/2026)*

Trong chặng cuối của dự án, tôi rà soát và hoàn thiện trọn bộ hồ sơ khoa học kỹ thuật đồng bộ giữa phần cứng chạy thật, dữ liệu ghi nhận, mã nguồn và tài liệu:

- **Hoàn thiện tài liệu hướng dẫn kỹ thuật và sử dụng:** Cập nhật đầy đủ hướng dẫn cài đặt, nạp mạch, chạy máy chủ và vận hành giao diện trong kho mã nguồn (`README.md`, `docs/user-guide.md`, `ui/README.md`, `firmware/esp32-csi-node/README.md`).
- **Biên tập Báo cáo tổng kết đề tài KHKT (`Bao_cao_KHKT_Safewave_chinh_thuc.docx`):** Trình bày rõ lý do chọn đề tài, giả thuyết khoa học, `3` câu hỏi nghiên cứu, sơ đồ khối hệ thống, sơ đồ bố trí tham chiếu `3` góc phòng, kết quả đo `29/11`–`30/11`–`07/12/2026` (kèm tỷ lệ lọc mẫu, so sánh hai bộ dò, bảng phân tích Telegram `~1,1 s` / `~12,2 s`), thảo luận `8` giới hạn và danh mục **`12` tài liệu tham khảo** chính thống đã kiểm tra chéo (WHO `21/10/2026`, Espressif, CMU, *ESP32-CSI-Tool*, *Widar*, RTI, Random Forest, RuView, Tăng Thị Hảo `2022`, Telegram Bot API).
- **Hoàn thiện bản Nhật ký nghiên cứu khoa học (`Nhat_ky_nghien_cuu_khoa_hoc_SafeWave_hoan_thien.docx`):** Hệ thống hóa toàn bộ hành trình từ khảo sát ban đầu, phản biện 6 hạn chế của mã nguồn gốc, quá trình nâng cấp từ 1 mạch lên 3 mạch ESP32-S3, thu đo thực tế đến kiểm thử 4 lớp và đối chiếu trung thực giới hạn, đồng bộ 100% số liệu sẵn sàng trình bày trước Hội đồng KHKT.

---

| **XÁC NHẬN CỦA GIÁO VIÊN HƯỚNG DẪN** | **Ninh Hòa, ngày 07 tháng 12 năm 2026**<br>**NGƯỜI THỰC HIỆN NGHIÊN CỨU** |
| :---: | :---: |
| *(Ký và ghi rõ họ tên)* | *(Ký và ghi rõ họ tên)* |
| <br><br><br> | <br><br><br> |
