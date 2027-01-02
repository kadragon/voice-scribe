# Voice Scribe

[검증 결과](docs/validation.md) · [GitHub 이슈](https://github.com/kadragon/voice-scribe/issues) · [기여 안내](CONTRIBUTING.md)

**English summary:** Voice Scribe records your microphone, system audio or both, or imports audio files, and saves the transcripts as Markdown notes. Transcription runs locally on your Mac once you have downloaded a speech model. It requires an Apple silicon Mac with macOS 15 or later. The rest of this README is in Korean, but the app menus are available in Korean and English. To contribute, see [CONTRIBUTING.md](CONTRIBUTING.md). The app code is available under the [MIT License](LICENSE).

마이크와 시스템 소리를 녹음하거나 음성 파일을 가져오면 Mac에서 전사합니다. 녹음 정보는 YAML로, 전사문과 시간 표시, 책갈피는 Markdown 본문에 저장합니다. Obsidian을 열어 둘 필요는 없습니다. 앱과 보관함, 전사 작업은 Rust로 구현했고 macOS 기능은 Swift로 연결합니다.

**[Voice Scribe 1.0.2 다운로드](https://github.com/kadragon/voice-scribe/releases/tag/v1.0.2) · Apple Silicon Mac, macOS 15 이상**

DMG를 열고 Voice Scribe를 응용 프로그램 폴더로 옮기세요. 앱은 임시 서명했으며 Apple 공증을 받지 않았습니다. 개발자 확인 경고가 뜨면 출처를 신뢰하는 경우에만 [Apple 안내](https://support.apple.com/ko-kr/102445)를 따르세요.

[macOS를 새로 설치한 Apple Silicon 가상 머신](docs/validation.md#installation-in-a-fresh-apple-silicon-vm)에서 설치와 첫 실행을 확인했습니다. 초기 상태의 실물 Mac에서 설치하는 단계는 아직 검증하지 않았습니다.

**1.0.0에서 업데이트하기** — 1.0.0에는 Sparkle 공개 키가 없어 처음 한 번은 직접 교체해야 합니다. Voice Scribe를 종료하고 1.0.2 DMG를 여세요. 앱을 응용 프로그램 폴더로 끌어다 놓고 **대치**를 선택한 뒤 해당 폴더에서 실행하세요. 업데이트 키가 포함된 버전에서는 **설정 → 일반 → 업데이트 확인**을 누르세요. 자동 확인은 기본적으로 꺼져 있습니다.

## 소스에서 빌드하기

Xcode, Cargo가 포함된 최신 안정판 Rust, Git, CMake, Python 3을 준비합니다. 인터넷에 연결한 상태에서 저장소 최상위 폴더에서 실행합니다.

```sh
bash scripts/engine.sh
bash scripts/package.sh
open dist/VoiceScribe-1.0.2.dmg
```

Voice Scribe를 응용 프로그램 폴더로 옮겨 실행합니다. macOS가 실행을 차단하면 보안 설정은 유지하고 빌드 출처를 확인하세요.

## 오프라인에서 첫 노트 만들기

메뉴는 한국어로 시작합니다. **설정 → 일반 → 메뉴 언어**에서 한국어와 English 중 하나를 선택하세요. 선택 즉시 메뉴 막대와 앱 화면이 바뀌고 재실행 후에도 유지됩니다. 전사 언어와 저장된 노트는 바뀌지 않습니다. 시스템 대화상자와 일부 진단 메시지는 원래 언어로 표시될 수 있습니다.

1. 설정 → 일반(**⌘,**)에서 녹음과 Markdown을 저장할 로컬 폴더를 각각 선택하고 쓰기 권한을 확인합니다. 기본 위치는 `~/Library/Application Support/VoiceScribe/` 아래의 `Audio`와 `Notes`입니다. 위치 기능은 꺼 두세요.
2. **Cohere Transcribe 2**를 내려받고 선택 상태를 확인하세요. 모델 설치가 끝날 때까지 인터넷 연결을 끊지 마세요. macOS에 Yuna 음성이 설치되어 있으면 다음 명령으로 합성 음성을 만들 수 있습니다.

   ```sh
   say -v Yuna -o example.aiff "오늘 회의 주제는 독서 모임입니다. 다음 주 화요일에 만납니다."
   afconvert -f WAVE -d LEI16@16000 -c 1 example.aiff example.wav
   ```

3. 인터넷 연결을 끊고 가져오기(**⌘O**)에서 `example.wav`를 선택합니다. 파일을 가져올 때는 마이크 권한이 필요 없습니다. 처리가 끝나면 Markdown 폴더에서 새 `.md` 파일을 열어 ‘독서 모임’과 ‘다음 주 화요일’이 기록됐는지 확인하세요. 다시 듣거나 전사하려면 원본 파일을 같은 위치에 두세요.
4. 보관함에서 전사문을 검토하세요. **⌘F**를 누르면 검색할 수 있습니다. 외부에서 편집한 노트와 충돌하면 사본을 저장해 두 버전을 보존할 수 있습니다. 덮어쓰면 외부에서 편집한 내용이 바뀌고, 취소하면 그대로 남습니다.

## 녹음과 개인정보

녹음하기 전에 참여자 모두의 동의를 받으세요. 화자 프로필을 저장할 때는 별도로 동의를 받고, 공유하기 전에 화자 이름을 확인하세요.

- 마이크, 시스템 오디오, 마이크 + 시스템 오디오 중 하나를 선택하세요. 마이크는 권한 확인에서, 시스템 오디오는 처음 사용할 때 권한을 요청합니다. 거부한 권한은 시스템 설정의 개인정보 보호 및 보안에서 확인하세요.
- 메뉴 막대 아이콘을 클릭하거나 **⌥⌘R**을 누르면 녹음을 시작하거나 멈춥니다. **⌥⌘B**로 책갈피를 추가하세요. 아이콘을 우클릭하면 보관함과 설정을 열 수 있습니다.
- 녹음은 기본적으로 계속 보관합니다. 자동 삭제를 켜면 처음 내보낸 뒤 7일, 30일 또는 90일이 지난 앱 녹음 중 삭제 대상 파일을 영구 삭제합니다. 보관하려면 ‘녹음 파일 영구 보관’을 선택하세요. 즐겨찾기만으로는 삭제를 막을 수 없습니다. 가져온 원본과 Markdown은 남습니다. 삭제된 녹음은 재생하거나 다시 전사할 수 없습니다.
- 프로필, 저장한 장소의 좌표, 보관함 정보는 Mac에만 저장합니다. 위치 기능을 켜면 Apple 서비스를 이용할 수 있습니다. 동기화 폴더에 저장하면 다른 서비스가 파일을 업로드할 수 있습니다. 오디오 링크에 로컬 경로가 포함될 수 있으므로 공유 전에 확인하세요.

**현재 소스에서 빌드한 앱**에서는 다음 기능도 사용할 수 있습니다.

- 같은 화자가 이어서 말한 구간은 전사 화면과 Markdown에서 한 문단으로 묶습니다. **화자 등록…**을 눌러 발화 구간으로 새 프로필을 만들거나 기존 화자로 지정하세요. 앱은 이 녹음으로 화자 인식을 보정합니다. 이름이 같은 프로필은 등록 순서대로 번호를 붙여 구분합니다.
- 녹음 상세 화면에서 처음 내보낸 시점과 현재 보관 기간을 기준으로 언제부터 삭제 대상이 되는지 확인할 수 있습니다. 재생 중에는 삭제를 보류합니다.
- 노트를 저장하는 순간 다른 앱도 저장하면 외부 편집본을 원래 위치로 되돌립니다. 복구에 실패하거나 그사이 편집이 또 겹치면 같은 폴더에 `Voice Scribe Recovery`로 시작하는 `.md.bak` 파일이 남을 수 있습니다. 이 파일과 원래 노트의 내용을 함께 확인하세요.

## 모델과 라이선스

앱 코드에는 [MIT 라이선스](LICENSE)가 적용됩니다. 의존성별 고지문은 앱의 Resources에 들어 있습니다. 모델은 Hugging Face에서 별도로 내려받아 SHA-256으로 검증합니다. 재배포 전에는 각 파일의 이용 조건을 확인하세요.

| 모델 | 다운로드 크기 | 앱에 표시된 라이선스 |
| --- | ---: | --- |
| [Cohere Transcribe 2, 2B Q4_K_M](https://huggingface.co/handy-computer/cohere-transcribe-2.0-gguf) · 기본 | 1.40 GB | Apache-2.0 |
| [Whisper Small / Base](https://huggingface.co/ggerganov/whisper.cpp) | 488 / 148 MB | MIT |
| [WeSpeaker](https://huggingface.co/FinDIT-Studio/dia-models) · 선택 사항, 화자 구분 | 27 MB | Apache-2.0 |

오류를 제보할 때는 앱과 macOS 버전, 합성 음성으로 재현하는 방법을 적어 주세요. 실제 녹음과 전사문, 프로필, 위치, 개인 경로는 제외하세요. 코드나 문서를 고치려면 [기여 안내](CONTRIBUTING.md)를 참고하세요.

## 화면 구성과 구현

[Apple의 디자인 지침](https://developer.apple.com/kr/design/human-interface-guidelines)에 따라 [사이드바](https://developer.apple.com/design/human-interface-guidelines/sidebars)에서 보관함 필터와 설정을 구분했습니다. **⌃⌘S**로 사이드바를 숨기거나 표시하세요. 어느 화면에서든 [도구 막대](https://developer.apple.com/design/human-interface-guidelines/toolbars)에서 녹음을 시작하거나 파일을 가져올 수 있습니다.

Rust로 만든 화면에는 eframe, egui, AccessKit, tray-icon과 자체 제작한 컨트롤, macOS 시스템 글꼴을 사용합니다. 오디오 처리와 위치 조회, 업데이트는 Swift가 맡습니다. 기본 모델인 [Cohere Transcribe 2](https://huggingface.co/CohereLabs/cohere-transcribe-2.0)는 transcribe-cpp로, Whisper는 whisper.cpp로 실행합니다. 화자 인식에는 ONNX Runtime에서 실행하는 WeSpeaker를 사용합니다.
