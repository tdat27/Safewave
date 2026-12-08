#!/usr/bin/env python3
"""
Telegram Fall-Alert Notifier & Interactive Confirmation Listener (Long Polling).

Reads `scripts/message_template.txt`, pulls live ESP32 sensing/fall context from
`sensing-server` (`/api/v1/multinode/status`), sends HTML alerts via BotFather API
with inline confirmation buttons (`callback_data="ack_fall:..."`), and listens to
`getUpdates` long polling so relatives can tap "✅ Đã kiểm tra" directly on
Telegram to silence/acknowledge the alarm on the server & web UI.
"""

from __future__ import annotations

import argparse
from datetime import datetime
import html
import json
import os
from pathlib import Path
import re
import signal
import socket
import sys
import time
from typing import Any
import requests
import urllib3.util.connection as urllib3_conn

# WSL2 / dual-stack Linux hosts often advertise a broken IPv6 gateway (Errno 101 Network is unreachable).
# Force IPv4 for Telegram Bot API HTTPS requests so sendMessage and getUpdates always connect cleanly.
urllib3_conn.allowed_gai_family = lambda: socket.AF_INET

# ==============================================================================
# NHẬP API TOKEN / SMS GATEWAY TRỰC TIẾP BẰNG CODE TẠI ĐÂY (KHÔNG NHẬP TRÊN WEB)
# ==============================================================================
# 1. Telegram BotFather Token: Dán chuỗi token của Bot vào dòng dưới (thay "DIEN_TOKEN_VAO_DAY").
#    Nếu để nguyên "DIEN_TOKEN_VAO_DAY", hệ thống sẽ dùng biến môi trường TG_BOT_TOKEN hoặc token đã lưu.
TELEGRAM_BOT_TOKEN = "DIEN_TOKEN_VAO_DAY"

# 2. SMS Gateway (tùy chọn khi chọn nền tảng SMS trên giao diện):
#    Điền URL webhook/API nhà cung cấp SMS (eSMS, SpeedSMS, Twilio, Webhook nội bộ...) và API Key.
SMS_API_URL = ""
SMS_API_KEY = ""
SMS_API_SECRET = ""
SMS_BRANDNAME = ""

TEMPLATE_PATH = Path(__file__).with_name("message_template.txt")
DEFAULT_SERVER_URL = "http://127.0.0.1:8080"

_RUNNING = True


def _handle_signal(_signum: int, _frame: Any) -> None:
    global _RUNNING
    _RUNNING = False


def fetch_esp32_fall_context(server_url: str = DEFAULT_SERVER_URL) -> dict[str, Any]:
    """Đọc snapshot ESP32 thật mới nhất từ /api/v1/multinode/status."""
    base = server_url.rstrip("/")
    resp = requests.get(f"{base}/api/v1/multinode/status", timeout=5)
    resp.raise_for_status()
    payload = resp.json()
    mn = payload.get("multinode", payload)
    fall = mn.get("fall") or {}
    persons = mn.get("tracked_persons") or []
    nodes = [n for n in (mn.get("nodes") or []) if n.get("online", True)]

    contrib = fall.get("contributing_nodes") or []
    if not contrib and nodes:
        contrib = [n.get("node_id") for n in nodes if n.get("node_id") is not None]
    node_list = ", ".join(f"N{nid}" for nid in contrib) if contrib else "ESP32"

    if persons:
        p0 = persons[0]
        coords = f"({float(p0.get('x_m', 0.0)):.2f}m, {float(p0.get('y_m', 0.0)):.2f}m)"
        zone = p0.get("zone") or fall.get("zone") or "Trong phòng"
    else:
        coords = "Chưa định vị 2D"
        zone = fall.get("zone") or "Trong phòng"

    confidence = float(fall.get("confidence", 0.0) or 0.0)
    reason = str(fall.get("reason") or "Phát hiện va chạm + bất động kéo dài")
    node_count = len(contrib) if contrib else len(nodes)
    alert_id = str(fall.get("triggered_at_ms") or int(time.time() * 1000))

    return {
        "room": zone,
        "coords": coords,
        "nodes": max(1, int(node_count or 1)),
        "node_list": node_list,
        "confidence": confidence,
        "reason": reason,
        "alert_id": alert_id,
    }


def build_custom_message(
    person_name: str,
    room: str,
    nodes: int,
    confidence: float,
    emergency_phone: str,
    *,
    coords: str = "Trong vùng giám sát",
    node_list: str | None = None,
    reason: str = "Va chạm mạnh kèm bất động sau ngã",
    alert_id: str = "live",
    template_path: Path = TEMPLATE_PATH,
) -> str:
    """Đọc template từ file text và chèn dữ liệu thực tế từ ESP32 vào tin nhắn."""
    template = template_path.read_text(encoding="utf-8")
    now_str = datetime.now().strftime("%H:%M:%S - %d/%m/%Y")
    resolved_nodes_txt = node_list or f"{nodes} node"

    return template.format(
        person_name=html.escape(person_name or "Người được giám sát"),
        room=html.escape(room or "Trong phòng"),
        coords=html.escape(coords or "—"),
        timestamp=now_str,
        nodes=int(nodes),
        node_list=html.escape(resolved_nodes_txt),
        confidence=float(confidence),
        confidence_pct=int(round(float(confidence) * 100)),
        emergency_phone=html.escape(emergency_phone or "Chưa cấu hình"),
        reason=html.escape(reason or "—"),
        alert_id=html.escape(str(alert_id)),
    )


def send_telegram_custom(
    token: str,
    chat_id: str,
    text: str,
    maps_url: str | None = None,
    *,
    alert_id: str = "live",
    include_ack_buttons: bool = True,
) -> tuple[bool, int | None]:
    """
    Gửi tin nhắn cảnh báo Telegram kèm nút callback_data 'Đã kiểm tra' và nút Google Maps (tùy chọn).

    Nút callback_data được luồng `--listen` (getUpdates Long Polling) bắt và gọi ngược về
    `POST /api/v1/fall/ack` hoặc `/api/v1/fall/false-positive` để ngưng kêu / tắt báo động.
    """
    url = f"https://api.telegram.org/bot{token}/sendMessage"
    payload: dict[str, Any] = {
        "chat_id": str(chat_id).strip(),
        "text": text,
        "parse_mode": "HTML",
        "disable_web_page_preview": True,
    }

    keyboard_rows: list[list[dict[str, str]]] = []
    if include_ack_buttons:
        keyboard_rows.append(
            [
                {
                    "text": "✅ Đã kiểm tra (Tắt báo động)",
                    "callback_data": f"ack_fall:{alert_id}",
                },
                {
                    "text": "⚠️ Báo nhầm",
                    "callback_data": f"fp_fall:{alert_id}",
                },
            ]
        )
    if maps_url and maps_url.strip():
        keyboard_rows.append(
            [{"text": "📍 Mở Google Maps tới nhà", "url": maps_url.strip()}]
        )
    if keyboard_rows:
        payload["reply_markup"] = {"inline_keyboard": keyboard_rows}

    last_exc: Exception | None = None
    for attempt in range(3):
        try:
            resp = requests.post(url, json=payload, timeout=12)
            resp.raise_for_status()
            data = resp.json()
            ok = bool(data.get("ok"))
            msg_id = (data.get("result") or {}).get("message_id")
            return ok, int(msg_id) if msg_id is not None else None
        except requests.exceptions.RequestException as exc:
            last_exc = exc
            if attempt < 2:
                time.sleep(0.8 * (attempt + 1))
    assert last_exc is not None
    raise last_exc


def _telegram_api_post(token: str, method: str, payload: dict[str, Any], timeout: int = 12) -> dict[str, Any]:
    url = f"https://api.telegram.org/bot{token}/{method}"
    last_exc: Exception | None = None
    for attempt in range(2):
        try:
            resp = requests.post(url, json=payload, timeout=timeout)
            resp.raise_for_status()
            return resp.json()
        except requests.exceptions.RequestException as exc:
            last_exc = exc
            if attempt == 0:
                time.sleep(0.6)
    assert last_exc is not None
    raise last_exc


def _ack_server_fall(server_url: str, action: str = "ack") -> tuple[bool, dict[str, Any]]:
    endpoint = "/api/v1/fall/false-positive" if action == "fp" else "/api/v1/fall/ack"
    resp = requests.post(f"{server_url.rstrip('/')}{endpoint}", timeout=5)
    resp.raise_for_status()
    return True, resp.json()


def _append_resolution_to_message(
    token: str,
    chat_id: int | str,
    message_id: int,
    orig_text: str,
    status_line: str,
) -> None:
    try:
        updated_text = f"{orig_text}\n\n{status_line}"
        _telegram_api_post(
            token,
            "editMessageText",
            {
                "chat_id": chat_id,
                "message_id": message_id,
                "text": updated_text,
                "reply_markup": {"inline_keyboard": []},
            },
        )
    except Exception:
        # Fallback if original message used HTML formatting tags: strip inline keyboard cleanly.
        try:
            _telegram_api_post(
                token,
                "editMessageReplyMarkup",
                {
                    "chat_id": chat_id,
                    "message_id": message_id,
                    "reply_markup": {"inline_keyboard": []},
                },
            )
            _telegram_api_post(
                token,
                "sendMessage",
                {
                    "chat_id": chat_id,
                    "text": status_line,
                    "reply_to_message_id": message_id,
                },
            )
        except Exception as exc:
            print(f"[telegram_alert] Cảnh báo cập nhật nút Telegram thất bại: {exc}", file=sys.stderr)


def listen_telegram_callbacks(
    token: str,
    server_url: str = DEFAULT_SERVER_URL,
    allowed_chat_id: str | None = None,
) -> None:
    """
    Chạy luồng lắng nghe Telegram getUpdates (Long Polling timeout=25s).
    Hễ người thân bấm '✅ Đã kiểm tra' hoặc '⚠️ Báo nhầm' -> gọi ngay API tắt báo động
    trên hệ thống Safewave để ngưng còi và ngưng nhắc lại.
    """
    signal.signal(signal.SIGTERM, _handle_signal)
    signal.signal(signal.SIGINT, _handle_signal)

    normalized_allowed = str(allowed_chat_id).strip() if allowed_chat_id else ""
    offset: int | None = None
    backoff = 2.0

    # Skip stale backlog updates queued before listener started so old button clicks won't replay.
    try:
        boot = requests.get(
            f"https://api.telegram.org/bot{token}/getUpdates",
            params={"offset": -1, "timeout": 0},
            timeout=8,
        ).json()
        results = boot.get("result") or []
        if results:
            offset = int(results[-1]["update_id"]) + 1
    except Exception:
        pass

    print(
        f"[telegram_alert] Long polling getUpdates đã sẵn sàng (server={server_url})",
        flush=True,
    )

    while _RUNNING:
        try:
            params: dict[str, Any] = {
                "timeout": 25,
                "allowed_updates": json.dumps(["callback_query", "message"]),
            }
            if offset is not None:
                params["offset"] = offset

            resp = requests.get(
                f"https://api.telegram.org/bot{token}/getUpdates",
                params=params,
                timeout=35,
            )
            resp.raise_for_status()
            body = resp.json()
            if not body.get("ok"):
                raise RuntimeError(f"Telegram getUpdates not ok: {body}")

            backoff = 2.0
            for upd in body.get("result") or []:
                offset = max(offset or 0, int(upd["update_id"]) + 1)

                cb = upd.get("callback_query")
                if cb:
                    cb_id = cb["id"]
                    data = str(cb.get("data") or "")
                    msg = cb.get("message") or {}
                    chat_id = str((msg.get("chat") or {}).get("id", ""))
                    message_id = msg.get("message_id")
                    from_user = (cb.get("from") or {}).get("first_name") or "Người thân"

                    if normalized_allowed and chat_id and chat_id != normalized_allowed:
                        _telegram_api_post(
                            token,
                            "answerCallbackQuery",
                            {"callback_query_id": cb_id, "text": "Chat ID không được cấp quyền.", "show_alert": True},
                        )
                        continue

                    if data.startswith("ack_fall:") or data.startswith("fp_fall:"):
                        action = "fp" if data.startswith("fp_fall:") else "ack"
                        try:
                            _ack_server_fall(server_url, action=action)
                            now_hm = datetime.now().strftime("%H:%M:%S %d/%m")
                            ack_toast = (
                                "✅ Đã đánh dấu báo nhầm & tắt còi!"
                                if action == "fp"
                                else "✅ Đã tắt báo động trên hệ thống!"
                            )
                            _telegram_api_post(
                                token,
                                "answerCallbackQuery",
                                {"callback_query_id": cb_id, "text": ack_toast, "show_alert": False},
                            )
                            if chat_id and message_id is not None:
                                resolved_line = (
                                    f"⚠️ {from_user} đã bấm Báo nhầm lúc {now_hm} — Đã tắt báo động."
                                    if action == "fp"
                                    else f"✅ {from_user} đã xác nhận Đã kiểm tra lúc {now_hm} — Hệ thống đã tắt báo động."
                                )
                                _append_resolution_to_message(
                                    token,
                                    chat_id,
                                    int(message_id),
                                    str(msg.get("text") or ""),
                                    resolved_line,
                                )
                            print(f"[telegram_alert] Đã nhận xác nhận '{action}' từ {from_user} -> tắt báo động OK", flush=True)
                        except Exception as exc:
                            _telegram_api_post(
                                token,
                                "answerCallbackQuery",
                                {"callback_query_id": cb_id, "text": f"Lỗi gọi server: {exc}", "show_alert": True},
                            )
                    continue

                # Optional text command convenience (/ack, /tat, /ok)
                msg = upd.get("message") or {}
                txt = str(msg.get("text") or "").strip().lower()
                chat_id = str((msg.get("chat") or {}).get("id", ""))
                if normalized_allowed and chat_id != normalized_allowed:
                    continue
                if txt in {"/ack", "/tat", "/ok", "da kiem tra", "đã kiểm tra"}:
                    try:
                        _ack_server_fall(server_url, action="ack")
                        _telegram_api_post(
                            token,
                            "sendMessage",
                            {
                                "chat_id": chat_id,
                                "text": "✅ Đã xác nhận tắt báo động trên hệ thống WiFi-DensePose.",
                                "reply_to_message_id": msg.get("message_id"),
                            },
                        )
                    except Exception as exc:
                        print(f"[telegram_alert] Lỗi xử lý lệnh {txt}: {exc}", file=sys.stderr)
        except Exception as exc:
            if not _RUNNING:
                break
            print(f"[telegram_alert] Lỗi polling: {exc} (thử lại sau {backoff:.0f}s)", file=sys.stderr, flush=True)
            time.sleep(backoff)
            backoff = min(backoff * 1.5, 20.0)


def resolve_telegram_token() -> str:
    """Ưu tiên env TG_BOT_TOKEN (do web/server truyền xuống), sau đó mới tới hằng số trong code."""
    env_tok = os.getenv("TG_BOT_TOKEN", "").strip()
    if env_tok and env_tok != "DIEN_TOKEN_VAO_DAY":
        return env_tok
    code_tok = TELEGRAM_BOT_TOKEN.strip()
    if code_tok and code_tok != "DIEN_TOKEN_VAO_DAY":
        return code_tok
    return ""


def send_sms_custom(phone: str, html_text: str) -> tuple[bool, int | None]:
    """
    Gửi tin nhắn cảnh báo qua nền tảng SMS Gateway cấu hình bằng code (SMS_API_URL / SMS_API_KEY).
    Tự động gỡ bỏ thẻ HTML để ra plain-text chuẩn SMS.
    """
    target_phone = phone.strip()
    if not target_phone:
        raise ValueError("Chưa nhập số điện thoại người nhận SMS trên giao diện!")
    api_url = os.getenv("SMS_API_URL", SMS_API_URL).strip()
    api_key = os.getenv("SMS_API_KEY", SMS_API_KEY).strip()
    api_secret = os.getenv("SMS_API_SECRET", SMS_API_SECRET).strip()
    brandname = os.getenv("SMS_BRANDNAME", SMS_BRANDNAME).strip()
    if not api_url:
        raise ValueError("Chưa cấu hình SMS_API_URL bằng code trong scripts/telegram_alert.py!")

    plain_text = html.unescape(re.sub(r"<[^>]+>", "", html_text)).strip()
    headers = {"Content-Type": "application/json"}
    if api_key:
        headers["Authorization"] = f"Bearer {api_key}"
    payload: dict[str, Any] = {
        "phone": target_phone,
        "to": target_phone,
        "message": plain_text,
        "text": plain_text,
        "content": plain_text,
        "api_key": api_key,
        "secret_key": api_secret,
        "brandname": brandname,
    }
    resp = requests.post(api_url, json=payload, headers=headers, timeout=12)
    resp.raise_for_status()
    return True, None


def main() -> int:
    parser = argparse.ArgumentParser(description="Safewave Telegram/SMS Fall Alert Notifier & Long-Polling Listener")
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--send", action="store_true", help="Đọc dữ liệu ESP32 thật từ server và gửi cảnh báo")
    mode.add_argument("--test", action="store_true", help="Gửi tin nhắn test thử kết nối")
    mode.add_argument("--listen", action="store_true", help="Chạy vòng lặp getUpdates (Long Polling) chờ người thân bấm Đã kiểm tra")
    parser.add_argument("--platform", default=os.getenv("ALERT_PLATFORM", "telegram"), choices=["telegram", "sms"])
    parser.add_argument("--server", default=os.getenv("SAFEWAVE_SERVER_URL", DEFAULT_SERVER_URL))
    args = parser.parse_args()

    platform = (args.platform or "telegram").strip().lower()
    token = resolve_telegram_token()
    chat_id = os.getenv("TG_CHAT_ID", "").strip()
    person_name = os.getenv("TG_PERSON_NAME", "Người giám sát").strip() or "Người giám sát"
    emergency_phone = os.getenv("TG_EMERGENCY_PHONE", "").strip()
    maps_url = os.getenv("TG_MAPS_URL", "").strip() or None

    if args.listen:
        if not token:
            print("Thiếu TELEGRAM_BOT_TOKEN trong scripts/telegram_alert.py hoặc TG_BOT_TOKEN!", file=sys.stderr)
            return 2
        listen_telegram_callbacks(token=token, server_url=args.server, allowed_chat_id=chat_id or None)
        return 0

    if platform == "telegram" and not token:
        print("Thiếu TELEGRAM_BOT_TOKEN! Hãy nhập API Token vào biến TELEGRAM_BOT_TOKEN trong scripts/telegram_alert.py.", file=sys.stderr)
        return 2
    if platform == "telegram" and (not chat_id or chat_id == "DIEN_CHAT_ID_VAO_DAY"):
        print("Thiếu Chat ID người nhận Telegram!", file=sys.stderr)
        return 2

    if args.send:
        ctx = fetch_esp32_fall_context(args.server)
    else:
        # --test mode: try reading live ESP32 node count/room if online, else clean sample
        try:
            ctx = fetch_esp32_fall_context(args.server)
            ctx["reason"] = f"TIN NHẮN THỬ NGHIỆM HỆ THỐNG · {ctx['reason']}"
            ctx["alert_id"] = f"test_{int(time.time())}"
            if ctx["confidence"] <= 0.0:
                ctx["confidence"] = 0.95
        except Exception:
            ctx = {
                "room": "Khu bàn máy (Test)",
                "coords": "(1.83m, 0.57m)",
                "nodes": 3,
                "node_list": "N1, N2, N3",
                "confidence": 0.95,
                "reason": "TIN NHẮN KIỂM TRA KẾT NỐI CẢNH BÁO",
                "alert_id": f"test_{int(time.time())}",
            }

    msg = build_custom_message(
        person_name=person_name,
        room=ctx["room"],
        nodes=ctx["nodes"],
        confidence=ctx["confidence"],
        emergency_phone=emergency_phone or "Chưa cấu hình",
        coords=ctx["coords"],
        node_list=ctx["node_list"],
        reason=ctx["reason"],
        alert_id=ctx["alert_id"],
    )

    if platform == "sms":
        ok, msg_id = send_sms_custom(emergency_phone, msg)
    else:
        ok, msg_id = send_telegram_custom(
            token=token,
            chat_id=chat_id,
            text=msg,
            maps_url=maps_url,
            alert_id=ctx["alert_id"],
            include_ack_buttons=True,
        )
    print(json.dumps({"ok": ok, "platform": platform, "message_id": msg_id, "alert_id": ctx["alert_id"]}), flush=True)
    return 0 if ok else 1


if __name__ == "__main__":
    raise SystemExit(main())
