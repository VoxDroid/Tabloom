import type { Language } from "./types";

export interface TranslationDict {
  appTitle: string;
  subtitle: string;
  navDeck: string;
  navProfiles: string;
  navEngine: string;
  navTelemetry: string;
  navLogs: string;
  navSettings: string;
  navAbout: string;
  start: string;
  pause: string;
  resume: string;
  stop: string;
  urlsLabel: string;
  concurrencyLabel: string;
  iterationsLabel: string;
  intervalLabel: string;
  jitterLabel: string;
  workerMatrix: string;
  activeWorkers: string;
  completedCycles: string;
  totalErrors: string;
  engineMode: string;
  httpTurbo: string;
  pooledCdp: string;
  dedicatedWindow: string;
  resourceBlocker: string;
  proxyPool: string;
  browserFlags: string;
  guardrails: string;
  platformCaps: string;
  clearLogs: string;
  exportLogs: string;
  exportSettings: string;
  importSettings: string;
  migrateV1: string;
  themeLabel: string;
  languageLabel: string;
  fontSizeLabel: string;
  autostartLabel: string;
  lockWindowLabel: string;
}

export const TRANSLATIONS: Record<Language, TranslationDict> = {
  en: {
    appTitle: "TABLOOM",
    subtitle: "100x Cel-Shaded Concurrency Studio",
    navDeck: "Deck",
    navProfiles: "Profiles",
    navEngine: "Engine",
    navTelemetry: "Telemetry",
    navLogs: "Logs",
    navSettings: "Settings",
    navAbout: "About",
    start: "Launch",
    pause: "Pause",
    resume: "Resume",
    stop: "E-Stop",
    urlsLabel: "Target URL Queue (one per line)",
    concurrencyLabel: "Concurrent Workers",
    iterationsLabel: "Cycles (0 = Infinite)",
    intervalLabel: "Interval (ms)",
    jitterLabel: "Jitter (±ms)",
    workerMatrix: "Live Worker Matrix",
    activeWorkers: "Active",
    completedCycles: "Cycles",
    totalErrors: "Errors",
    engineMode: "3-Tier Engine",
    httpTurbo: "HTTP Turbo (1,000x)",
    pooledCdp: "Pooled CDP (100x)",
    dedicatedWindow: "Dedicated Window",
    resourceBlocker: "CDP Resource Blocker",
    proxyPool: "Proxy Pool & Rotation",
    browserFlags: "Chromium Launch Flags",
    guardrails: "Auto-Throttle Guardrails",
    platformCaps: "Platform Capabilities",
    clearLogs: "Clear",
    exportLogs: "Export",
    exportSettings: "Export JSON",
    importSettings: "Import JSON",
    migrateV1: "Migrate v1 JSON",
    themeLabel: "Studio Palette",
    languageLabel: "Language",
    fontSizeLabel: "UI Scale (px)",
    autostartLabel: "Launch at system startup",
    lockWindowLabel: "Lock studio window size",
  },
  ja: {
    appTitle: "TABLOOM",
    subtitle: "100倍並列ブラウザー自動化スタジオ",
    navDeck: "デッキ",
    navProfiles: "プロファイル",
    navEngine: "エンジン",
    navTelemetry: "計測",
    navLogs: "ログ",
    navSettings: "設定",
    navAbout: "情報",
    start: "開始",
    pause: "一時停止",
    resume: "再開",
    stop: "緊急停止",
    urlsLabel: "対象URLキュー（1行に1つ）",
    concurrencyLabel: "並列ワーカー数",
    iterationsLabel: "反復回数（0=無限）",
    intervalLabel: "間隔 (ms)",
    jitterLabel: "ジッター (±ms)",
    workerMatrix: "ライブワーカー行列",
    activeWorkers: "稼働中",
    completedCycles: "完了数",
    totalErrors: "エラー",
    engineMode: "3層エンジン",
    httpTurbo: "HTTPターボ (1,000x)",
    pooledCdp: "プールCDP (100x)",
    dedicatedWindow: "専用ウィンドウ",
    resourceBlocker: "CDPリソース遮断",
    proxyPool: "プロキシプール",
    browserFlags: "Chromium起動フラグ",
    guardrails: "自動スロットル保護",
    platformCaps: "プラットフォーム機能",
    clearLogs: "消去",
    exportLogs: "出力",
    exportSettings: "JSON出力",
    importSettings: "JSON読込",
    migrateV1: "v1設定移行",
    themeLabel: "スタジオテーマ",
    languageLabel: "言語",
    fontSizeLabel: "文字サイズ (px)",
    autostartLabel: "システム起動時に実行",
    lockWindowLabel: "ウィンドウサイズ固定",
  },
  ko: {
    appTitle: "TABLOOM",
    subtitle: "100배 동시성 스튜디오 인스트루먼트",
    navDeck: "데크",
    navProfiles: "프로필",
    navEngine: "엔진",
    navTelemetry: "모니터",
    navLogs: "로그",
    navSettings: "설정",
    navAbout: "정보",
    start: "실행",
    pause: "일시정지",
    resume: "재개",
    stop: "긴급중지",
    urlsLabel: "대상 URL 큐 (줄바꿈 구분)",
    concurrencyLabel: "동시 워커 수",
    iterationsLabel: "반복 횟수 (0 = 무한)",
    intervalLabel: "간격 (ms)",
    jitterLabel: "지터 (±ms)",
    workerMatrix: "실시간 워커 매트릭스",
    activeWorkers: "활성",
    completedCycles: "완료",
    totalErrors: "오류",
    engineMode: "3계층 엔진",
    httpTurbo: "HTTP 터보 (1,000x)",
    pooledCdp: "풀링 CDP (100x)",
    dedicatedWindow: "전용 창",
    resourceBlocker: "CDP 리소스 차단",
    proxyPool: "프록시 풀 & 로테이션",
    browserFlags: "Chromium 실행 플래그",
    guardrails: "자동 스로틀 가드레일",
    platformCaps: "플랫폼 기능",
    clearLogs: "지우기",
    exportLogs: "내보내기",
    exportSettings: "JSON 내보내기",
    importSettings: "JSON 가져오기",
    migrateV1: "v1 설정 마이그레이션",
    themeLabel: "스튜디오 테마",
    languageLabel: "언어",
    fontSizeLabel: "글꼴 크기 (px)",
    autostartLabel: "시스템 시작 시 자동 실행",
    lockWindowLabel: "창 크기 고정",
  },
  zh: {
    appTitle: "TABLOOM",
    subtitle: "100倍并发浏览器任务工作室",
    navDeck: "主控台",
    navProfiles: "配置队列",
    navEngine: "引擎",
    navTelemetry: "遥测",
    navLogs: "日志",
    navSettings: "设置",
    navAbout: "关于",
    start: "启动",
    pause: "暂停",
    resume: "继续",
    stop: "急停",
    urlsLabel: "目标 URL 队列（每行一个）",
    concurrencyLabel: "并发工作线程",
    iterationsLabel: "循环次数（0 = 无限）",
    intervalLabel: "间隔 (ms)",
    jitterLabel: "抖动 (±ms)",
    workerMatrix: "实时工作矩阵",
    activeWorkers: "运行中",
    completedCycles: "已完成",
    totalErrors: "错误",
    engineMode: "三层引擎",
    httpTurbo: "HTTP 极速 (1,000x)",
    pooledCdp: "池化 CDP (100x)",
    dedicatedWindow: "独立窗口",
    resourceBlocker: "CDP 资源拦截",
    proxyPool: "代理池轮换",
    browserFlags: "Chromium 启动参数",
    guardrails: "自动限流保护",
    platformCaps: "平台专属能力",
    clearLogs: "清空",
    exportLogs: "导出",
    exportSettings: "导出 JSON",
    importSettings: "导入 JSON",
    migrateV1: "迁移 v1 配置",
    themeLabel: "工作室配色",
    languageLabel: "界面语言",
    fontSizeLabel: "字体大小 (px)",
    autostartLabel: "开机自启动",
    lockWindowLabel: "锁定窗口尺寸",
  },
  fil: {
    appTitle: "TABLOOM",
    subtitle: "100x Cel-Shaded Studio Instrument",
    navDeck: "Deck",
    navProfiles: "Profiles",
    navEngine: "Makina",
    navTelemetry: "Sistema",
    navLogs: "Logs",
    navSettings: "Settings",
    navAbout: "Tungkol",
    start: "Simulan",
    pause: "I-pause",
    resume: "Ituloy",
    stop: "Ihinto",
    urlsLabel: "Listahan ng URL (isa bawat linya)",
    concurrencyLabel: "Sabay-sabay na Worker",
    iterationsLabel: "Ikot (0 = Walang hanggan)",
    intervalLabel: "Pagitan (ms)",
    jitterLabel: "Jitter (±ms)",
    workerMatrix: "Live na Worker Matrix",
    activeWorkers: "Aktibo",
    completedCycles: "Natapos",
    totalErrors: "Error",
    engineMode: "3-Tier na Makina",
    httpTurbo: "HTTP Turbo (1,000x)",
    pooledCdp: "Pooled CDP (100x)",
    dedicatedWindow: "Hiwalay na Window",
    resourceBlocker: "CDP Resource Blocker",
    proxyPool: "Proxy Pool at Rotation",
    browserFlags: "Mga Flag ng Chromium",
    guardrails: "Auto-Throttle Guardrails",
    platformCaps: "Kakayahan ng Platform",
    clearLogs: "Burahin",
    exportLogs: "I-export",
    exportSettings: "I-export ang JSON",
    importSettings: "I-import ang JSON",
    migrateV1: "I-migrate ang v1 JSON",
    themeLabel: "Tema ng Studio",
    languageLabel: "Wika",
    fontSizeLabel: "Laki ng Teksto (px)",
    autostartLabel: "Buksan sa startup ng sistema",
    lockWindowLabel: "I-lock ang laki ng window",
  },
};

export function t(lang: Language): TranslationDict {
  return TRANSLATIONS[lang];
}
