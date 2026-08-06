# Focus

이 PC를 **건드리지 않는 동안**의 시간을 재는 스톱워치입니다.

보통 앱은 사용자의 조작을 기다리지만 이 앱은 반대입니다.
마우스나 키보드 입력이 들어오면 집중이 깨진 것으로 보고 타이머를 멈추고, 5초간 아무 입력이 없으면 다시 재개합니다. 공부하거나 다른 기기로 일하는 동안 이 PC 앞에 켜 두는 용도로 쓸 수 있습니다.

측정이 시작되면 방해금지를 위해 화면은 4.8초에 걸쳐 거의 사라집니다.

## 실행

```bash
npm install
```

```bash
npm run tauri dev
```

릴리스 빌드 (`.msi` / `.exe` 가 `src-tauri/target/release/bundle/` 에 생성됩니다):

```bash
npm run tauri build
```

테스트:

```bash
cd src-tauri && cargo test
```

### 필요한 도구

Node 18+, Rust (stable-msvc), Visual Studio 2022 Build Tools의 "C++ 데스크톱 개발" 워크로드가 필요합니다. WebView2는 Windows 11에 내장되어 있습니다.

## 사용법

배경을 끌어 옮길 수 있고, **앱 종료는 우측 상단 햄버거 → 집중 탭 하단**에 있습니다. `Esc` 로도 패널이 열립니다.

시작 전에 시계 위 입력란에 **무엇에 집중할지** 적을 수 있습니다 (선택, 64자). 적어 두면 Discord 활동과 기록 목록에 함께 남고, 종료할 때 `{시간} 동안 {작업명}에 몰두했습니다` 로 요약됩니다. `Enter` 로도 시작할 수 있습니다.

| 상태 | 화면 |
|---|---|
| 대기 | 작업명 입력란, 시계, `시작` 버튼 |
| 측정 중 | 거의 빈 검은 화면 (의도된 동작) |
| 일시정지 | 시계가 밝아지고 `종료` 버튼과 재개 카운트다운 선이 나타남 |

기록 탭 위쪽에 **오늘·이번 주 합계**가 표시됩니다 (주는 월요일 시작).

**집중 시간 30초 미만 세션은 저장되지 않습니다.** 결과 화면에 `30초 미만이라 기록하지 않았습니다` 가 표시됩니다.
(기준값은 `session.rs` 의 `MIN_RECORDED_US` 입니다)

일시정지 상태에서는 `종료` 오른쪽에 **자물쇠 버튼**이 뜹니다. 누르면 5초 자동 재개가 무기한 억제되고, 다시 누르면 해제되며 카운트다운이 다시 시작됩니다. 화면의 글을 읽거나 영상을 보거나 대화하는 것처럼 **입력이 필요 없는 방해**를 받을 때 쓸 수 있습니다.

## Discord 활동 표시

`src-tauri/src/presence.rs` 의 `DISCORD_APP_ID` 를 사용합니다. Discord에 표시되는 제목은 그 Application의 **이름**이므로, 바꾸려면 [Discord 개발자 포털](https://discord.com/developers/applications)에서 이름을 고치세요 (재빌드 X).

다른 Application으로 바꾸려면 상수를 교체하거나, 재빌드 없이 시험만 하려면 환경변수 `FOCUS_DISCORD_APP_ID` 로 덮어쓰세요.

App ID가 유효한지는 Discord를 켠 채로 확인할 수 있습니다:

```bash
cd src-tauri && cargo test --lib -- --ignored --nocapture discord_accepts
```

이 검사가 따로 필요한 이유는 `DiscordIpcClient::connect` 가 알려주지 않기 때문입니다 — 크레이트의 `send_handshake` 는 응답을 읽고 버립니다(소스에 `TODO: Return an Err if the handshake is rejected` 가 그대로 남아 있습니다). 그래서 **ID가 틀려도 연결은 성공한 것처럼 보이고** 나중에 `set_activity` 에서야 조용히 실패합니다. 위 테스트는 핸드셰이크를 직접 주고받아 Discord가 실제로 보낸 프레임을 확인하며, 활동은 설정하지 않으므로 프로필에 아무것도 남기지 않습니다.

| 상태 | 표시 |
|---|---|
| 대기 | 아무것도 표시하지 않음 (프로필에 상태를 상주시키지 않기 위해) |
| 측정 중 | **작업명** + `집중 중` + Discord가 직접 세는 경과 시간 |
| 일시정지 | **작업명** + `일시정지` / `일시정지 (고정)` · 멈춘 집중 시간 |

작업명을 입력하지 않았으면 `집중 중` 이 제목 자리로 올라옵니다. 대표 이미지는 Rich Presence → Art Assets에 **`icon`** 키로 올린 에셋을 씁니다 (`presence.rs` 의 `LARGE_IMAGE`). 에셋을 새로 올린 직후에는 Discord에 반영되기까지 몇 분 걸릴 수 있습니다.

측정 중 경과 시간은 Discord의 자체 타이머로 표시됩니다. 시작 시각을 "지금 − 누적 집중 시간"으로 주기 때문에 **일시정지 구간이 빠진 집중 시간**이 표시되며, 앱이 주기적으로 갱신하지 않습니다.

Discord가 꺼져 있거나 도중에 종료돼도 타이머에는 아무 영향이 없습니다 — 별도 스레드에서 30초마다 재연결만 시도합니다.

## 구조

```
src/                프론트엔드 (Vanilla TS + Vite)
  main.ts           배선, rAF 루프
  clock.ts          스냅샷 보간 + 포맷
  activity.ts       2계층 입력 감지 (앱 내)
  panel.ts          햄버거 패널, 집중/기록 탭
  styles.css        docs/design-spec.md 의 구현
src-tauri/src/
  session.rs        상태 기계 (단위 테스트 대상)
  monitor.rs        50ms 폴링 루프, 이벤트 emit
  idle/             1계층 입력 감지 (OS 전역) — 플랫폼 분기가 여기에만 있음
  store.rs          SessionStore 트레잇 + JSON 구현
  commands.rs       프론트엔드 API
docs/design-spec.md 디자인 스펙 — styles.css 의 유일한 출처
```

### 시간은 Rust가 소유합니다

JS 타이머는 스로틀링과 GC 지연에 취약하고 `Date.now()` 는 시스템 시계 변경에 흔들립니다. 백엔드가 `Instant`(단조 증가 시계)로 누적하고, 프론트엔드는 상태가 바뀔 때 받은 스냅샷을 `requestAnimationFrame` 으로 보간만 합니다. 초당 60번 IPC를 하지 않으면서도 화면은 매끄럽고, 새 스냅샷이 올 때마다 재동기화되므로 표류가 쌓이지 않습니다.

### 입력 감지는 2계층입니다

**1계층 (OS 전역)** — `src-tauri/src/idle/windows.rs` 가 `GetLastInputInfo` 를 50ms마다 폴링합니다. 앱이 최소화되어 있어도 PC 전체의 입력을 잡습니다. 전역 후킹(`SetWindowsHookEx`)이 아니라 폴링이라 백신 오탐도, 관리자 권한도 필요 없습니다.

**2계층 (앱 내)** — `src/activity.ts` 의 DOM 리스너입니다. Windows에선 1계층과 중복되지만, iOS/Android는 앱이 다른 앱의 입력을 관찰하는 것을 OS가 금지하므로 **거기서는 이것이 유일한 감지 수단**입니다.

플랫폼 분기는 `src-tauri/src/idle/` 안에만 있습니다. macOS를 추가하려면 `macos.rs` 에 `CGEventSourceSecondsSinceLastEventType` 을 넣으면 되고, 상태 기계와 프론트엔드는 손대지 않아도 됩니다.

## 기록

`%APPDATA%\com.focus.stopwatch\sessions.json` 에 저장됩니다. 임시 파일에 쓴 뒤 rename 하는 원자적 쓰기라, 몇 시간짜리 세션이 쓰기 도중 종료로 날아가지 않습니다.

**저장이 먼저, 초기화가 나중입니다.** `stop` 은 `peek_outcome` 으로 결과를 읽어 파일에 쓴 뒤에야 `reset` 을 부릅니다. 반대 순서였다면 파일이 잠겨 있거나 JSON이 깨졌을 때 세션이 메모리에서 이미 지워진 뒤라 두 시간짜리 기록이 복구 불가능하게 사라집니다. 저장에 실패하면 세션은 그대로 살아 있고 버튼에 `저장 실패 · 다시 시도` 가 뜹니다.

```json
{
  "schema_version": 1,
  "device_id": "9f2c…",
  "sessions": [
    {
      "id": "3a7e…",
      "started_at": "2026-08-04T12:00:00.000Z",
      "ended_at": "2026-08-04T12:52:13.482Z",
      "focus_us": 3133482000,
      "paused_us": 61000000,
      "pause_count": 4,
      "synced": false
    }
  ]
}
```

`id` · `device_id` · `synced` 는 지금 쓰이지 않습니다. 나중에 클라우드 동기화를 붙일 때 **스키마 마이그레이션 없이** 증분 업로드와 다기기 병합이 되도록 미리 넣어 둔 것입니다. `store.rs` 의 `SessionStore` 트레잇에 `CloudStore` 를 구현해 끼우면 호출부는 그대로 둘 수 있습니다.

## 알아 둘 것

- **시간은 마이크로초로 저장되지만 화면에는 밀리초까지만 표시합니다.** 6자리 소수를 60fps로 갱신하면 화면에서 가장 눈길을 끄는 요소가 되어 앱의 목적과 정면으로 충돌합니다. `clock.ts` 의 `format()` 한 곳만 고치면 바꿀 수 있습니다.
- **시작 직후 1.2초는 입력을 무시합니다** (`session.rs` 의 `START_GRACE_MS`). 시작 버튼을 누르는 것 자체가 입력이고 마우스에서 손을 떼는 데도 시간이 걸립니다. 이게 없으면 시작하자마자 일시정지됩니다.
- **패널이 열려 있는 동안은 자동 재개가 억제됩니다.** 기록을 읽는 동안에는 마우스가 움직이지 않아 OS가 유휴로 보고하는데, 그대로 두면 읽는 도중 타이머가 재개되고 화면이 눈앞에서 사라집니다.
- **절전이나 화면 잠금 중에도 계속 측정합니다.** 책을 보는 동안 화면이 꺼지는 것은 집중이 깨진 게 아니기 때문입니다.

## Android 빌드 — 현재 막혀 있음

Rust 쪽은 통과합니다. `aarch64-linux-android` 로 121 MB짜리 `libfocus_lib.so` 가 정상 생성되며, Discord 프레즌스는 `#[cfg(desktop)]` 으로 빠지고 입력 감지는 2계층으로 자동 전환됩니다. **막는 것은 전부 이 PC의 환경이지 코드가 아닙니다.**

두 가지를 바꿔야 APK가 나옵니다.

**1. 프로젝트를 ASCII 경로로 옮겨야 합니다.** 현재 경로에 한글이 들어 있어 Android 툴체인이 두 지점에서 거부합니다.

- NDK 링커(`ld.lld`)가 오브젝트 파일을 열지 못합니다 — 오류에 경로가 CP949 바이트로 깨져 나옵니다
- Android Gradle Plugin이 아예 빌드를 거부합니다: *"Your project path contains non-ASCII characters"*

`CARGO_TARGET_DIR` 을 ASCII 경로로 두면 첫 번째는 우회되지만 두 번째는 우회할 수 없습니다. `android.overridePathCheck=true` 로 경고를 끌 수는 있으나 AGP가 경고하는 그대로 실패합니다.

**2. Windows 개발자 모드를 켜야 합니다.** `tauri android build` 는 `.so` 를 jniLibs로 심볼릭 링크하는데, Windows에서 심링크 생성은 개발자 모드나 관리자 권한을 요구합니다. 설정 → 개인 정보 및 보안 → 개발자용에서 켤 수 있습니다.

둘 다 갖춰지면:

```bash
npm run tauri android init
```

```bash
npm run tauri -- android build --debug --target aarch64 --apk
```

필요한 SDK는 이미 갖춰져 있습니다 — NDK 28.2, platforms 34–36, build-tools. `JAVA_HOME` 은 Android Studio 번들 JDK(`%ProgramFiles%\Android\Android Studio\jbr`, JDK 21)를 씁니다. 시스템에 설치된 Java 26은 Gradle이 지원하지 않습니다.

## 크로스플랫폼

Windows만 빌드하지만 구조는 이식을 전제로 합니다. `npx tauri icon` 이 iOS/Android 아이콘까지 이미 생성해 두었습니다.

```bash
npm run tauri android init
```

**macOS/iOS는 `idle/macos.rs` 추가가, Android는 2계층만으로 동작이 각각 필요합니다.**
