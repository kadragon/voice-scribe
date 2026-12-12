"""Generate synthetic inputs only. No microphone access."""
from pathlib import Path
import subprocess
import wave

root = Path(".build/samples")
root.mkdir(exist_ok=True)
topics = ["인공지능", "기후 변화", "교육 정책", "건강 관리", "우주 탐사",
          "지역 경제", "역사 교육", "온라인 수업", "도시 계획", "독서 모임"]
tools = ["Swift", "Python", "Google", "Markdown", "Zoom", "Apple", "Excel", "GitHub", "PDF", "Open AI"]
long = bytearray()
for i, (topic, tool) in enumerate(zip(topics, tools)):
    phrases = [f"오늘 회의 주제는 {topic}입니다.", f"{tool} 사용 방법을 설명합니다.",
               "다음 주 화요일에 만납니다.", "참석자는 모두 다섯 명입니다.", "이것이 마지막 문장입니다."]
    text = " [[slnc 500]] ".join(phrases)
    (root / f"{i}.txt").write_text("\n".join(phrases))
    subprocess.run(["say", "-v", "Yuna", "-o", root / "out.aiff", text], check=True)
    subprocess.run(["afconvert", "-f", "WAVE", "-d", "LEI16@16000", "-c", "1",
                    root / "out.aiff", root / f"{i}.wav"], check=True)
    with wave.open(str(root / f"{i}.wav")) as source:
        data = source.readframes(source.getnframes())
        long.extend(data.ljust(30 * 32000, b"\0") + data.rjust(30 * 32000, b"\0"))
with wave.open(str(root / "ten.wav"), "wb") as target:
    target.setparams((1, 2, 16000, 0, "NONE", ""))
    target.writeframes(long)
for index, voice in enumerate(["Yuna", "Eddy (한국어(한국))", "Flo (한국어(한국))", "Reed (한국어(한국))"]):
    for part, text in enumerate(["오늘 회의 주제는 일정입니다. 참석하신 모든 분들께 감사드립니다.",
                                 "안녕하세요. 오늘은 학교 현장에서 활용할 수 있는 도구를 알아보겠습니다.",
                                 "다음 주 화요일에 다시 만나요. 오늘도 좋은 하루 보내세요."]):
        subprocess.run(["say", "-v", voice, "-o", root / "out.aiff", text], check=True)
        subprocess.run(["afconvert", "-f", "WAVE", "-d", "LEI16@16000", "-c", "1",
                        root / "out.aiff", root / f"voice-{index}-{part}.wav"], check=True)
