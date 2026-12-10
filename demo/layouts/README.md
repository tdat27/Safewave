# Cấu hình bố trí SafeWave 3D (`layouts/`)

Mỗi tệp `.json` trong thư mục này mô tả **một ngôi nhà hoặc một căn phòng**. Tệp gồm tường, cửa, nội thất, router, laptop, các bo ESP32-S3, ổ cắm 5 V và đường đi tuần của người thử. Trang `index.html` đọc các tệp này rồi dựng mô hình 3D.

| Tệp | Nội dung |
|---|---|
| `manifest.json` | Danh sách bố trí hiện trong ô chọn và bố trí mặc định |
| `house-small.json` | Nhà nhỏ 8,4 × 6,2 m: router + laptop ở phòng khách, 3 bo phủ mọi phòng |
| `bedroom.json` | Phòng ngủ đơn giống phòng thử nghiệm |
| `bathroom.json` | Nhà vệ sinh: router và cả 3 bo đặt **bên ngoài** phòng |
| `layout.schema.json` | JSON Schema, VS Code dùng để gợi ý và báo lỗi khi gõ |

## Thêm một loại phòng mới (ví dụ phòng bệnh)

1. Chép `bedroom.json` thành `ward.json`, đổi `"id": "ward"`, `"name": "Phòng bệnh"`, `"category": "hospital"`.
2. Sửa `rooms`, `walls` và `furniture`. Có thể dùng mẫu `"template": "hospital-bed"` hoặc `"medical-cabinet"`.
3. Khai báo trong `manifest.json`:
   ```json
   { "id": "ward", "file": "ward.json" }
   ```
4. Cập nhật bản nhúng dự phòng (để trang vẫn chạy khi mở bằng `file://` hoặc khi chỉ deploy riêng `index.html`):
   ```bash
   python3 tools/embed_layouts.py
   ```

Cách khác: kéo thả trong mô hình, vào **Laptop → Cài đặt → Xuất bố trí hiện tại** để tải về tệp JSON đúng chuẩn, rồi chép vào đây.

## Quy ước tọa độ

- Đơn vị mét. Trục **x** sang phải, trục **y** về phía trước (đi xuống trong Top View), trục **z** là chiều cao.
- `rooms[].rect` và `walls[].from/to` tính theo **tâm tường**. Động cơ tự cắt các khối ở góc và chỗ giao chữ T để không chồng nhau.
- `site.bounds` là khu đất bao quanh (sân, hành lang, phòng kế bên). Mọi thiết bị kéo được trong vùng này, **kể cả ra ngoài phòng**.
- `openings[].at` là `[đầu, cuối]` dọc theo trục của bức tường. Cửa đi dùng `swing` (−1/+1) để chọn phía cánh cửa mở.
- `devices.nodes`: 3 phần tử đầu là cấu hình chuẩn, phần tử 4–6 dùng cho chế độ "6 bo".
- Phòng có `"type": "bathroom"` được coi là vùng ướt. Nên đặt router và bo ở ngoài.

## Mở thử một bố trí bằng đường dẫn

`index.html?layout=bathroom` mở thẳng bố trí nhà vệ sinh.

> Mô hình sóng (đường đi thêm song tĩnh Fresnel) là giả lập minh họa. Mô hình bỏ qua suy hao xuyên tường khi tính vùng phủ, chỉ cộng suy hao này vào RSSI hiển thị. Các con số phần trăm phủ sóng chưa phải dữ liệu đo thực tế.
