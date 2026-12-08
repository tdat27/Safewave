# Nhật ký toàn bộ thay đổi của Copilot trong dự án

Ngày tạo: 28-11-2026

Tài liệu này tổng hợp các thay đổi do Copilot thực hiện hoặc đề xuất trong lịch sử phiên làm việc của dự án, từ 16-11-2026 đến 28-11-2026. Nội dung được xây dựng từ:

- nhật ký 8 phiên làm việc trong lịch sử dự án;
- danh sách file đã được chỉnh sửa trong các phiên;
- mã nguồn và cấu hình hiện tại;
- kết quả build, nạp firmware, kiểm tra UDP và kiểm tra giao diện.

## 1. Tóm tắt tổng quan

Các công việc tập trung vào ba luồng chính:

1. Chẩn đoán và khắc phục đường truyền CSI từ ba ESP32-S3.
2. Sửa mã nguồn firmware, server và giao diện để phân biệt đúng từng node.
3. Xây dựng giao diện Realtime Focus đơn giản, responsive và hỗ trợ cảnh báo té ngã.

Các phiên làm việc đã thực hiện thay đổi với nhiều phạm vi khác nhau. Một số phiên chỉ chẩn đoán hoặc thử nghiệm và không thay đổi mã nguồn.

## 2. Giai đoạn 16-11-2026 đến 17-11-2026

### 2.1 Chẩn đoán server Rust

Khi chạy:

```bash
cargo run -p wifi-densepose-sensing-server -- --http-port 3000 --source udp
```

đã xác định:

- lệnh nên chạy từ thư mục Rust workspace;
- `udp` không phải giá trị nguồn được hỗ trợ trong mã nguồn;
- các giá trị nguồn hợp lệ gồm `auto`, `wifi`, `esp32`, `simulate`;
- server nên chạy bằng `--source esp32` để nhận dữ liệu ESP32;
- server phải bind UDP port `5005`.

### 2.2 Khởi động và cấu hình server

Đã khởi động server và thử nghiệm truy cập giao diện. Server đã được xác nhận hoạt động tại:

- HTTP: `127.0.0.1:3000`;
- WebSocket: `127.0.0.1:8765`;
- UDP: `0.0.0.0:5005`.

### 2.3 Sửa cấu hình VS Code

File [.vscode/tasks.json](../.vscode/tasks.json) đã được sửa để cấu hình task chạy Rust bằng executable Cargo phù hợp.

### 2.4 Sửa giao diện

Đã bỏ font ngoài khỏi [ui/style.css](../ui/style.css) để loại bỏ lỗi HTTP 404 không cần thiết.

### 2.5 Phát hiện lỗi phân tích RSSI và Node ID

Đã xác định hai lỗi trong đường dữ liệu:

- gói CSI ghi RSSI tại byte 16, trong khi server đọc sai vị trí;
- firmware mặc định có thể sử dụng cùng một Node ID build-time cho nhiều bo mạch.

Đã xác định cần cấp Node ID riêng `1`, `2`, `3` cho từng ESP32.

### 2.6 Kiểm tra mạng

Đã hướng dẫn và kiểm tra bằng `tcpdump`. Trong lần đo ban đầu không bắt được gói UDP nào tới cổng `5005`.

Kết luận: không thể chứng minh ESP32 không gửi dữ liệu chỉ từ phép đo UDP ban đầu; cần kiểm tra đồng thời IP đích, cổng, mạng Wi-Fi và địa chỉ máy chủ.

## 3. Giai đoạn 22-11-2026

### 3.1 Kiểm tra ba ESP32-S3

Đã nhận dạng và kiểm tra ba bo mạch:

| Mạch | MAC đã nhận dạng | Thông tin |
|---|---|---|
| Mạch 1 | `a0:85:e3:e2:ba:c8` | ESP32-S3 rev 0.2, PSRAM 8 MB, flash 16 MB |
| Mạch 2 | `84:fc:e6:58:78:14` | ESP32-S3 rev 0.2, PSRAM 8 MB, flash 16 MB |
| Mạch 3 | `f0:9e:9e:37:e8:50` | ESP32-S3 rev 0.2, PSRAM 8 MB, flash 16 MB |

### 3.2 Sửa lỗi watchdog

Đã phát hiện và sửa lỗi watchdog CPU1 trong [firmware/esp32-csi-node/main/edge_processing.c](../firmware/esp32-csi-node/main/edge_processing.c).

Thay đổi liên quan:

- thay khoảng chờ `pdMS_TO_TICKS(1)` không hiệu quả thành ít nhất một RTOS tick;
- build firmware thành công;
- nạp riêng partition ứng dụng tại `0x10000` cho từng bo mạch;
- không xóa bootloader, partition table hoặc NVS.

### 3.3 Nạp và xác minh firmware cho từng mạch

Đã kiểm tra, build và nạp firmware đã sửa cho:

- mạch 1;
- mạch 2;
- mạch 3.

Sau mỗi lần nạp đã theo dõi serial ít nhất 20 giây. Không thấy watchdog tái diễn.

### 3.4 Phát hiện trùng Node ID

Đã xác định nguyên nhân ba bo mạch có thể phát cùng một `node_id=1`:

- [firmware/esp32-csi-node/main/nvs_config.c](../firmware/esp32-csi-node/main/nvs_config.c) đọc Node ID từ NVS;
- serializer và phần xử lý edge có thể vẫn sử dụng `CONFIG_CSI_NODE_ID`;
- hằng build mặc định có thể vẫn là `1`.

### 3.5 Sửa firmware để dùng Node ID runtime

Đã sửa firmware để các luồng gửi sử dụng giá trị Node ID runtime từ NVS thay cho hằng build-time.

Các file firmware liên quan gồm:

- [firmware/esp32-csi-node/main/main.c](../firmware/esp32-csi-node/main/main.c);
- [firmware/esp32-csi-node/main/csi_collector.c](../firmware/esp32-csi-node/main/csi_collector.c);
- [firmware/esp32-csi-node/main/csi_collector.h](../firmware/esp32-csi-node/main/csi_collector.h);
- [firmware/esp32-csi-node/main/edge_processing.c](../firmware/esp32-csi-node/main/edge_processing.c);
- [firmware/esp32-csi-node/main/edge_processing.h](../firmware/esp32-csi-node/main/edge_processing.h);
- [firmware/esp32-csi-node/main/wasm_runtime.c](../firmware/esp32-csi-node/main/wasm_runtime.c);
- [firmware/esp32-csi-node/main/wasm_runtime.h](../firmware/esp32-csi-node/main/wasm_runtime.h);
- [firmware/esp32-csi-node/main/nvs_config.c](../firmware/esp32-csi-node/main/nvs_config.c);
- [firmware/esp32-csi-node/main/nvs_config.h](../firmware/esp32-csi-node/main/nvs_config.h);
- [firmware/esp32-csi-node/main/Kconfig.projbuild](../firmware/esp32-csi-node/main/Kconfig.projbuild);
- [firmware/esp32-csi-node/README.md](../firmware/esp32-csi-node/README.md).

Đã nạp firmware mới cho từng bo mạch trong khi giữ nguyên NVS. Kết quả xác minh:

- mạch 1 phát `node_id=1`;
- mạch 2 phát `node_id=2`;
- mạch 3 phát `node_id=3`.

## 4. Giai đoạn 23-11-2026

### 4.1 Sửa server để lưu dữ liệu theo từng nguồn

Trước đây server giữ một frame CSI gần nhất và tạo danh sách node chỉ chứa một phần tử.

Đã sửa [v1/src/sensing/ws_server.py](../v1/src/sensing/ws_server.py) để:

- lưu frame gần nhất theo tổ hợp IP nguồn và Node ID;
- trả danh sách các node đang hoạt động trong cửa sổ thời gian;
- ghi log khi phát hiện sender mới;
- không tạo node ESP32 giả khi chưa nhận dữ liệu thật;
- chạy UDP listener liên tục thay vì chỉ dò trong một cửa sổ ngắn lúc khởi động.

### 4.2 Bổ sung test đa node

Đã bổ sung test mô phỏng trong [v1/tests/unit/test_esp32_udp_collector.py](../v1/tests/unit/test_esp32_udp_collector.py).

Đã xác nhận test mô phỏng hai node hoạt động trong lần kiểm tra. Các test hoàn chỉnh không thể chạy qua VS Code controller do môi trường test bị chặn trong phiên đó.

### 4.3 Sửa kiểu dữ liệu cho mobile

Đã chỉnh [ui/mobile/src/types/sensing.ts](../ui/mobile/src/types/sensing.ts) để phù hợp với dữ liệu sensing đã được mở rộng.

### 4.4 Sửa task chẩn đoán

Đã cập nhật [.vscode/tasks.json](../.vscode/tasks.json) để hỗ trợ chạy tác vụ kiểm tra ba sender và sau đó gỡ tác vụ thu tạm thời.

### 4.5 Sửa lỗi tương thích NVS và TDM

Đã phát hiện và xử lý các vấn đề liên quan:

- cấu hình SSID mạng phân biệt chữ hoa/thường;
- địa chỉ IP máy chủ phải trỏ tới địa chỉ thực của máy;
- Node ID và TDM slot cần khớp giữa ba bo mạch;
- cấu hình TDM ban đầu chỉ được lưu, chưa thực sự điều khiển lịch gửi.

### 4.6 Triển khai lịch TDM thật

Đã bổ sung cơ chế gửi theo TDM trong [firmware/esp32-csi-node/main/csi_collector.c](../firmware/esp32-csi-node/main/csi_collector.c):

- mỗi node giữ frame CSI mới nhất;
- slot gửi 50 ms dựa trên TSF của AP Wi-Fi;
- có khoảng bảo vệ 2 ms;
- frame được gửi đúng theo slot node đã cấu hình;
- giới hạn gửi tối đa 10 Hz để giảm nguy cơ làm lwIP hết packet buffer.

Luồng này được truyền cấu hình slot từ [firmware/esp32-csi-node/main/main.c](../firmware/esp32-csi-node/main/main.c).

Đã nạp firmware TDM mới lần lượt vào ba bo mạch và giữ nguyên NVS.

Kết quả từng node:

- mạch 1 xác nhận gửi UDP thành công 83 gói, không có lỗi trong lần đo riêng;
- mạch 2 xác nhận 262 gói gửi thành công, không có lỗi trong một phút đo riêng;
- mạch 3 xác nhận khoảng 366 gói trong phép đo riêng.

### 4.7 Kiểm tra đồng thời

Các phép đo đồng thời ban đầu chưa xác nhận đủ ba bo mạch:

- một số lượt chỉ nhận được Node 1 và 2;
- một số lượt không nhận được Node 3;
- một số lượt chỉ thấy một node.

Các nguyên nhân nghi ngờ được kiểm tra gồm:

- sai địa chỉ IP server;
- sai SSID hoặc mật khẩu;
- sai Node ID;
- sai TDM slot;
- khác BSSID/AP hoặc đồng hồ TSF không cùng nguồn;
- nguồn điện dự phòng yếu;
- lỗi lwIP `sendto ENOMEM`.

### 4.8 Chẩn đoán nguồn điện

Đã tiến hành đổi chéo pin nguồn giữa các bo mạch.

Kết quả cho thấy lỗi mất node đi theo pin/cấp nguồn, không đi theo firmware hay bo mạch:

- mạch 3 hoạt động khi dùng pin ban đầu của mạch 1;
- mạch 1 mất tín hiệu khi dùng pin ban đầu của mạch 3.

Khuyến nghị đã đưa ra: thay pin/cáp nguồn dự phòng bằng nguồn 5 V ổn định và kiểm tra điện áp khi mạch phát Wi-Fi.

## 5. Giai đoạn 25-11-2026

### 5.1 Sửa lỗi `sendto ENOMEM`

Đã xác định firmware nhiều luồng CSI có thể gửi quá nhanh, làm cạn packet buffer lwIP.

Đã giới hạn tốc độ gửi trong [firmware/esp32-csi-node/main/csi_collector.c](../firmware/esp32-csi-node/main/csi_collector.c):

- tối thiểu 100 ms giữa hai lần gửi;
- tốc độ tối đa khoảng 10 Hz;
- dùng frame CSI mới nhất trong luồng TDM thay vì gửi trực tiếp trong callback;
- bỏ qua callback khi interval chưa đủ.

TDM mới giúp giảm cạnh tranh gửi UDP và tránh các lỗi `sendto ENOMEM` lặp lại.

### 5.2 Xác minh ba mạch sau khi đồng bộ mạng

Sau khi chỉnh mạng và địa chỉ máy, phép đo 40 mẫu trong khoảng 20,4 giây xác nhận cả ba node xuất hiện đủ 40/40:

- mạch 1: `192.168.110.19`;
- mạch 2: `192.168.110.111`;
- mạch 3: `192.168.110.34`.

Đây là kết quả xác nhận ba node truyền dữ liệu đồng thời thành công trong một phép đo thực tế.

## 6. Giai đoạn 25-11-2026 đến 26-11-2026

### 6.1 Tạo giao diện Realtime Focus

Đã tạo giao diện độc lập tại [ui/live-focus.html](../ui/live-focus.html).

Giao diện có:

- khung xương người ở màn hình chính;
- thanh trạng thái hệ thống;
- số người phát hiện;
- số ESP32 còn hoạt động;
- trạng thái server;
- sơ đồ bố trí tam giác cho ba ESP32;
- RSSI từng node;
- khu vực, độ tin cậy và trạng thái té ngã;
- chế độ dữ liệu mô phỏng;
- chế độ dữ liệu ESP32 thật.

### 6.2 Thêm liên kết vào giao diện chính

Đã thêm mục **Realtime Focus** vào [ui/index.html](../ui/index.html) để truy cập giao diện mới từ dashboard chính.

### 6.3 Bổ sung cảnh báo té ngã

Đã bổ sung cảnh báo nổi bật trên [ui/live-focus.html](../ui/live-focus.html):

- xử lý sự kiện `edge_vitals`;
- hiển thị `NGHI NGỜ TÉ NGÃ`;
- giữ cảnh báo cho đến khi người dùng bấm `Đã kiểm tra`;
- không lặp lại cảnh báo trong cùng một event;
- cho phép bật lại sau khi dữ liệu fall state trở về false rồi có event mới.

Đã kiểm thử bằng sự kiện giả lập. Chưa có cơ sở xác nhận độ chính xác cảnh báo té ngã trên dữ liệu thật.

### 6.4 Tối ưu bố trí tam giác

Đã bổ sung sơ đồ:

- node 1 ở góc trên;
- node 2 ở góc trái;
- node 3 ở góc phải;
- đánh dấu số lượng node hoạt động theo dạng `n/3`;
- hiển thị trạng thái từng node và RSSI.

Lưu ý: sơ đồ tam giác hiện là tham chiếu bố trí, chưa phải bản đồ tọa độ được hiệu chuẩn.

### 6.5 Tối ưu responsive

Đã chỉnh CSS và bố cục để hoạt động trên:

- laptop;
- tablet;
- điện thoại từ 320 px trở lên.

Đã kiểm tra:

- không phát hiện tràn ngang;
- trang cuộn dọc hợp lý trên màn hình thấp;
- cảnh báo té ngã hiển thị vừa trong màn hình hẹp;
- nút xác nhận cảnh báo hoạt động.

### 6.6 Sửa hiển thị RSSI

Đã sửa parser trong [rust-port/wifi-densepose-rs/crates/wifi-densepose-sensing-server/src/main.rs](../rust-port/wifi-densepose-rs/crates/wifi-densepose-sensing-server/src/main.rs).

Vấn đề:

- server đọc byte không chứa RSSI;
- giao diện luôn nhận giá trị `0 dBm`.

Sau khi sửa, server đã hiển thị mức RSSI âm hợp lệ, ví dụ trong khoảng `-31` đến `-51 dBm`.

### 6.7 Sửa hiển thị số người

Đã phát hiện backend hiện tạo số người bằng heuristic thay vì kết quả pose/detection đã xác nhận.

Giao diện đã được sửa để:

- hiển thị `1+` khi có hiện diện thay vì tự suy diễn số người chính xác;
- không vẽ khung xương giả khi không có pose thật;
- ghi rõ giới hạn của dữ liệu pose hoặc heuristic;
- không nhận vùng giả làm vị trí người thật.

Đếm chính xác nhiều người và định vị thật vẫn phụ thuộc mô hình huấn luyện hoặc pipeline pose đã xác nhận.

### 6.8 Sửa trạng thái node

Đã thay logic đếm trạng thái:

- node chỉ được xem là hoạt động khi nhận gói trong 10 giây gần nhất;
- hiển thị đúng số node nhận được thay vì mặc định `3/3`;
- nếu không nhận đủ ba gói, số lượng không còn được bịa.

Trong phép đo cuối của server bằng hai hoặc ba node, giao diện phản ánh dữ liệu nhận được thay vì chỉ hiển thị cấu hình mong muốn.

### 6.9 Chạy server chế độ mô phỏng

Đã khởi động server ở chế độ mô phỏng và kiểm tra giao diện.

Các kết quả:

- server hoạt động trên HTTP `8080`;
- WebSocket hoạt động trên `8765`;
- giao diện cập nhật dữ liệu mô phỏng;
- giao diện hiển thị `1 người mô phỏng` và `0/3 ESP32`.
- dữ liệu mô phỏng không bị nhầm với dữ liệu từ phần cứng.

### 6.10 Chạy server với ESP32 thật

Đã khởi động server ở chế độ ESP32 và mở giao diện Realtime Focus.

Đã xác nhận:

- server nhận telemetry UDP từ ESP32;
- RSSI được đọc đúng;
- WebSocket truyền dữ liệu realtime;
- trạng thái node dựa trên gói gần nhất.

Trong một phép kiểm tra, server nhận ba node ID nhưng người dùng xác nhận chỉ bật hai bo mạch. Vì vậy giao diện không giả định ba bo mạch vật lý chỉ từ ba ID; cần đối chiếu cấu hình NVS hoặc IP nguồn.

## 7. Thay đổi tài liệu

Các tài liệu đã được cập nhật hoặc bổ sung trong các phiên làm việc:

- [docs/adr/ADR-039-esp32-edge-intelligence.md](adr/ADR-039-esp32-edge-intelligence.md);
- [docs/ddd/hardware-platform-domain-model.md](ddd/hardware-platform-domain-model.md);
- [docs/ddd/ruvsense-domain-model.md](ddd/ruvsense-domain-model.md);
- [docs/user-guide.md](user-guide.md);
- [ui/README.md](../ui/README.md);
- [README.md](../README.md);
- [firmware/esp32-csi-node/README.md](../firmware/esp32-csi-node/README.md);

Ngoài ra, file [.vscode/tasks.json](../.vscode/tasks.json) được cập nhật cho các luồng build, chạy server và kiểm tra.

## 8. Danh sách file có thay đổi theo nhật ký phiên

Danh sách dưới đây tập hợp các file do Copilot ghi nhận đã chỉnh sửa trong lịch sử phiên làm việc:

- `.vscode/tasks.json`
- `README.md`
- `docs/adr/ADR-039-esp32-edge-intelligence.md`
- `docs/ddd/hardware-platform-domain-model.md`
- `docs/ddd/ruvsense-domain-model.md`
- `docs/user-guide.md`
- `firmware/esp32-csi-node/README.md`
- `firmware/esp32-csi-node/main/Kconfig.projbuild`
- `firmware/esp32-csi-node/main/csi_collector.c`
- `firmware/esp32-csi-node/main/csi_collector.h`
- `firmware/esp32-csi-node/main/edge_processing.c`
- `firmware/esp32-csi-node/main/edge_processing.h`
- `firmware/esp32-csi-node/main/main.c`
- `firmware/esp32-csi-node/main/nvs_config.c`
- `firmware/esp32-csi-node/main/nvs_config.h`
- `firmware/esp32-csi-node/main/wasm_runtime.c`
- `firmware/esp32-csi-node/main/wasm_runtime.h`
- `firmware/esp32-csi-node/provision.py`
- `scripts/provision.py`
- `rust-port/wifi-densepose-rs/crates/wifi-densepose-sensing-server/src/main.rs`
- `ui/index.html`
- `ui/live-focus.html`
- `ui/style.css`
- `ui/README.md`
- `ui/mobile/src/types/sensing.ts`
- `v1/src/sensing/ws_server.py`
- `v1/tests/unit/test_esp32_udp_collector.py`

Danh sách này mô tả file được ghi nhận trong phiên thay đổi. Không thay thế `git diff`; một số file có thể đã được chỉnh sửa thêm ngoài phạm vi phiên hoặc chưa được commit.

## 9. Kết quả kiểm chứng

### 9.1 Build

- build firmware ESP-IDF đã thành công ở nhiều lượt;
- cảnh báo biên dịch trong phần WASM có xuất hiện nhưng không ngăn build;
- server Rust đã build và chạy ở HTTP 8080 hoặc 3000 tùy phiên.

### 9.2 Nạp firmware

- app firmware đã được nạp tại `0x10000` cho ba bo mạch;
- hash đã được xác minh ở các lượt nạp mạch 1, 2 và 3;
- NVS đã được giữ nguyên trong các lượt nạp app;
- NVS không được xóa hoặc ghi đè trong các phiên nạp firmware.

### 9.3 UDP

- đã nhận dữ liệu trực tiếp từ Node 1, 2 và 3;
- một phép đo xác nhận cả ba node xuất hiện đủ trong 40/40 mẫu;
- các phép đo khác bị mất node do mạng, nguồn điện, cấu hình hoặc ENOMEM;
- không có bằng chứng cuối cùng cho thấy mọi tình huống phần cứng đều ổn định.

### 9.4 Giao diện

- dashboard tải thành công;
- Realtime Focus tải thành công;
- `/health` trả trạng thái hoạt động;
- WebSocket nhận dữ liệu mô phỏng hoặc ESP32;
- responsive đã kiểm tra từ 320 px trở lên;
- cảnh báo té ngã đã kiểm thử bằng dữ liệu giả.

## 10. Các thay đổi chưa hoàn tất hoặc còn giới hạn

1. Chưa có dữ liệu té ngã có nhãn để đánh giá độ chính xác thuật toán.
2. Chưa xác nhận tọa độ người trong phòng theo mặt phẳng tam giác đã hiệu chuẩn.
3. Chưa có pose keypoint hoặc đa người được mô hình huấn luyện xác nhận.
4. Cấu hình TDM dựa trên TSF có thể không ổn nếu ba node kết nối tới BSSID khác nhau.
5. RSSI đã được sửa parser nhưng độ tin cậy định vị vẫn phụ thuộc chất lượng Wi-Fi.
6. Không nên xem ba Node ID là ba bo mạch vật lý nếu cấu hình NVS chưa được đối chiếu.
7. Cảnh báo `fall_detected` chỉ là kết quả firmware heuristic; giao diện không tự xác nhận.
8. Các lần đo phần cứng không phải kiểm thử dài hạn liên tục.

## 11. Trạng thái cuối cùng được ghi nhận

- Firmware đã hỗ trợ Node ID runtime, TDM, giới hạn 10 Hz và edge-processing.
- Server đã lưu trạng thái riêng theo sender và WebSocket list.
- Giao diện Realtime Focus đã được xây dựng và responsive.
- Giao diện đã sửa hiển thị RSSI và số người.
- Cảnh báo té ngã đã được bổ sung.
- Ba bo mạch đã từng được xác nhận truyền cùng lúc trong một phép đo thực tế sau khi đồng bộ mạng.
- Một số phép đo khác vẫn cho thấy node bị thiếu; vì vậy vấn đề phối hợp phần cứng và nguồn điện cần tiếp tục theo dõi.
