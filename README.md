# SafeWave

**SafeWave** là nguyên mẫu hệ thống giám sát an toàn và phát hiện té ngã không hình ảnh qua sóng Wi-Fi CSI (*Channel State Information*), sử dụng 03 bo mạch **ESP32-S3** thu thụ động từ một bộ phát Wi-Fi 2,4 GHz sẵn có trong phòng, kết hợp máy chủ **Rust** xử lý thời gian thực, giao diện web **Realtime Focus** và cảnh báo hai chiều qua **Telegram**.

- **Không camera, không thu âm, không thiết bị đeo** — dữ liệu CSI được giữ và xử lý hoàn toàn cục bộ trên máy tính tại nhà.
- **Đồng bộ 3 bo thu theo khe thời gian (TDM)** — mỗi bo mang mã `1–3` trong bộ nhớ bất biến NVS, gửi UDP tuần tự `25 ms/bo` (chu kỳ `75 ms`) bám đồng hồ TSF của router.
- **Bộ dò té ngã nhiều giai đoạn & cảnh báo Telegram hai chiều** — kết hợp phát hiện va chạm, kiểm tra pha nằm yên, lọc đi bộ đều, tự tắt khi phục hồi, đếm ngược `10/20/30 s` và hỗ trợ nút xác nhận / báo nhầm từ Telegram.
- Video demo : https://drive.google.com/file/d/1W7eZIM5Jyr4v6DR_XVv1uUForYgKCM3W/view?usp=drive_link
- Mô hình demo: https://safewave3d.vercel.app/

---

## Cấu trúc thư mục

| Đường dẫn | Nội dung chính |
|---|---|
| [`firmware/esp32-csi-node/`](firmware/esp32-csi-node) | Mã nguồn firmware ESP-IDF v5.2 cho ESP32-S3 (`main/`), phân vùng nhớ và công cụ nạp NVS (`provision.py`) |
| [`rust-port/wifi-densepose-rs/`](rust-port/wifi-densepose-rs) | Máy chủ xử lý Rust (`sensing-server`), bộ dò đa bo (`multinode.rs`), tinh chỉnh ngoại tuyến (`fall-tuner`), học máy ngữ cảnh (`stage3_ml.rs`), cầu nối Telegram (`telegram.rs`) và crate quét Wi-Fi (`wifi-densepose-wifiscan`) |
| [`ui/live-focus.html`](ui/live-focus.html) | Giao diện web theo dõi trực tiếp đa bo, hiệu chuẩn nền, bản đồ RTI `16×16` và còi cảnh báo |
| [`scripts/`](scripts) | Kịch bản cầu nối Telegram hai chiều (`telegram_alert.py`), mẫu tin nhắn (`message_template.txt`) và công cụ đo độ bền/gõ bàn (`measure_sync_and_tap.py`) |
| [`data/`](data) | Cấu hình phòng (`room_config.json`), hiệu chuẩn (`calibration.json`), tham số dò ngã (`fall_params.json`), điểm neo (`spatial_anchors.json`), mô hình Random Forest (`models/stage3_rf_bundle.json`) và dữ liệu đo thực tế (`recordings/`, `stage3_dataset/`) |
| [`typst/`](typst) | Mã nguồn báo cáo KHKT (`main.typ`) và bản tóm tắt dự án (`tom_tat_du_an.typ`) |
| [`docs/`](docs) | Nhật ký nghiên cứu khoa học, nhật ký kỹ thuật, notebook sinh hình (`safewave_report_figures.ipynb`) và biểu đồ minh họa (`figures/`, `evidence/`) |

---

## Cài đặt & Chạy nhanh

### 1. Tải mã nguồn

```bash
git clone https://github.com/tdat27/Safewave.git
cd Safewave
```

### 2. Chạy kiểm thử và khởi động máy chủ Rust

Yêu cầu: **Rust** (stable, `cargo`).

```bash
cd rust-port/wifi-densepose-rs

# Chạy bộ kiểm thử đơn vị & tích hợp (235 bài kiểm thử)
cargo test --workspace --no-default-features

# Khởi động máy chủ nhận CSI từ 3 bo ESP32-S3 qua UDP :5005
cargo run -p wifi-densepose-sensing-server --no-default-features -- \
  --source esp32 --udp-port 5005 --http-port 8080 --ws-port 8765 \
  --tick-ms 100 --ui-path ../../ui --bind-addr 0.0.0.0
```

Sau khi máy chủ chạy, mở trình duyệt tại `http://127.0.0.1:8080/live-focus.html` (hoặc `http://127.0.0.1:8080`).

Để chạy công cụ phát lại và tinh chỉnh ngưỡng ngoại tuyến `fall-tuner`:

```bash
cd rust-port/wifi-densepose-rs
cargo run -p wifi-densepose-sensing-server --bin fall-tuner --no-default-features -- replay --split all
```

### 3. Biên dịch & cấu hình firmware ESP32-S3

Yêu cầu: **ESP-IDF v5.2**, **Python 3.10+** (`esptool`, `pyserial` khi nạp mạch).

```bash
cd firmware/esp32-csi-node
idf.py set-target esp32s3
idf.py build

# Xem tùy chọn nạp SSID, mật khẩu Wi-Fi, IP máy chủ và node_id (1..3) vào NVS
python3 provision.py --help
```

### 4. Cảnh báo Telegram hai chiều

Cài `requests` cho Python rồi cấp token qua biến môi trường `TG_BOT_TOKEN` và `TG_CHAT_ID` (hoặc cấu hình trong `data/telegram_config.json` cục bộ — tệp này được `.gitignore` bỏ qua để không lộ khóa lên Git):

```bash
python3 scripts/telegram_alert.py --help
```

---

## Giấy phép & Nguồn kế thừa

- Mã nguồn phát hành theo giấy phép [MIT](LICENSE).
- Dự án kế thừa bộ khung đóng gói gói tin CSI nhị phân (`0xC5110001` / `0xC5110002`), nền tảng Rust `wifi-densepose-wifiscan` và khung firmware ESP-IDF ban đầu từ mã nguồn mở [RuView (`ruvnet/wifi-densepose`)](https://github.com/ruvnet/wifi-densepose) tại commit `bc5408b`.
