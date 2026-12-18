// Tools beyond per-pal editing: legality check, import from another
// save, technology, and the server-wide view (guilds, diagnosis, world
// options). Each is a thin form over one or two backend calls.
import { useCallback, useEffect, useState } from "react";
import { Icon, Modal } from "./App";
import { Gauge } from "./Gauge";
import {
  Diagnose, ExtractIcons, FetchIcons, PickFolder, FixIllegalPals, ForeignPals, Guilds, IllegalPals, ImportPals, MoveToGuild,
  PickSaveFile, SetGuildAdmin, SetTech, SetTechPoints, SetWorldOptions, Technologies, WorldOptions,
  type ForeignPal, type Guild, type Illegal, type Techs, type WorldOption,
} from "./api";

type Say = (m: string, bad?: boolean) => void;

export function IllegalDialog({ uid, onClose, say, onFixed }: { uid: string; onClose: () => void; say: Say; onFixed: () => Promise<void> }) {
  const [list, setList] = useState<Illegal[] | null>(null);
  const load = useCallback(() => {
    IllegalPals(uid).then(setList).catch((e) => say(String(e), true));
  }, [uid, say]);
  useEffect(load, [load]);
  async function fix() {
    try {
      const n = await FixIllegalPals(uid);
      say(`${n}마리를 한도 안으로 맞췄습니다`);
      await onFixed();
      load();
    } catch (e: any) {
      say(String(e), true);
    }
  }
  const fixable = (list ?? []).some((p) => p.problems.some((x) => !x.startsWith("모르는")));
  return (
    <Modal title="능력치 한도 점검" onClose={onClose}>
      <div className="modal-body stack-body">
        <div className="hint">
          레벨, 개체값, 응축, 적성 같은 값이 게임 한도를 벗어난 팰을 찾습니다. 다른 에디터나 치트로 만든 팰이 여기 걸리기 쉽습니다.
          <b>한도 안으로 맞추기</b>를 누르면 벗어난 숫자는 한도 안으로 맞추고, 개수가 넘치는 패시브와 스킬은 뒤에서부터 지웁니다.
          "모르는 …"으로 나오는 ID는 이 에디터의 표가 최신 패치를 못 따라간 것일 수도 있어서, 알려 주기만 하고 지우지 않습니다.
        </div>
        {list === null ? (
          <div className="empty">검사 중…</div>
        ) : list.length === 0 ? (
          <div className="status-banner ok">
            <span aria-hidden="true">✓</span>
            <span>한도를 넘은 팰이 없습니다.</span>
          </div>
        ) : (
          <div className="illegal-list">
            {list.map((p) => (
              <div key={p.instanceId} className="illegal-row">
                <div className="illegal-head">
                  <span className="lv-pill">Lv{p.level}</span>
                  <span>{p.name}</span>
                </div>
                <div className="problem-tags">
                  {p.problems.map((prob, i) => {
                    const unknown = prob.startsWith("모르는");
                    return (
                      <span
                        key={i}
                        className={`problem-tag ${unknown ? "unknown" : ""}`}
                      >
                        <span aria-hidden="true">{unknown ? "?" : "⚠"}</span>
                        {prob}
                      </span>
                    );
                  })}
                </div>
              </div>
            ))}
          </div>
        )}
        <div className="stack-actions">
          <button className="primary" disabled={!fixable} onClick={fix}>한도 안으로 맞추기</button>
        </div>
      </div>
    </Modal>
  );
}

export function ImportDialog({ uid, onClose, say, onDone }: { uid: string; onClose: () => void; say: Say; onDone: () => Promise<void> }) {
  const [pals, setPals] = useState<ForeignPal[]>([]);
  const [from, setFrom] = useState("");
  const [owner, setOwner] = useState("");
  const [picked, setPicked] = useState<Set<string>>(new Set());
  async function open() {
    try {
      const path = await PickSaveFile();
      if (!path) return;
      setPals(await ForeignPals(path));
      setFrom(path);
      setPicked(new Set());
    } catch (e: any) {
      say(String(e), true);
    }
  }
  async function run() {
    try {
      const n = await ImportPals(uid, [...picked]);
      say(`${n}마리를 팰박스로 가져왔습니다`);
      await onDone();
      onClose();
    } catch (e: any) {
      say(String(e), true);
    }
  }
  const owners = [...new Set(pals.map((p) => p.owner))];
  const shown = pals.filter((p) => !owner || p.owner === owner);
  const toggle = (id: string) => {
    const next = new Set(picked);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    setPicked(next);
  };
  return (
    <Modal title="다른 세이브에서 팰 가져오기" onClose={onClose}>
      <div className="modal-body stack-body">
        <div className="hint">
          다른 월드의 <b>Level.sav</b>를 열어 팰을 골라 이 플레이어의 팰박스로 복사합니다. 원본 파일은 바꾸지 않습니다.
        </div>
        <div className="toolbar">
          <button onClick={open}>세이브 고르기</button>
          {from && <span className="muted small">{from}</span>}
          {owners.length > 0 && (
            <select value={owner} onChange={(e) => setOwner(e.target.value)}>
              <option value="">모든 주인</option>
              {owners.map((o) => <option key={o} value={o}>{o || "(이름 없음)"}</option>)}
            </select>
          )}
        </div>
        <div className="pal-picker">
          {shown.map((p) => (
            <button key={p.instanceId} className={`card pal-card ${picked.has(p.instanceId) ? "picked" : ""}`} onClick={() => toggle(p.instanceId)}>
              <div className="icon-frame">
                <Icon file={p.icon} alt={p.name} />
              </div>
              <div className="info">
                <div className="title">{p.name}</div>
                <div className="card-meta-row">
                  <span className="lv-pill">Lv{p.level}</span>
                  <span className="sub">{p.owner || "(이름 없음)"}</span>
                </div>
              </div>
            </button>
          ))}
        </div>
        <div className="stack-actions">
          <button className="primary" disabled={picked.size === 0} onClick={run}>{picked.size}마리 가져오기</button>
        </div>
      </div>
    </Modal>
  );
}

export function TechSection({ uid, say, onChanged }: { uid: string; say: Say; onChanged: () => Promise<void> }) {
  const [t, setT] = useState<Techs | null>(null);
  const [err, setErr] = useState("");
  const [q, setQ] = useState("");
  const [points, setPoints] = useState(0);
  const [boss, setBoss] = useState(0);
  const load = useCallback(() => {
    Technologies(uid)
      .then((x) => { setT(x); setPoints(x.points); setBoss(x.bossPoints); setErr(""); })
      .catch((e) => setErr(String(e)));
  }, [uid]);
  useEffect(load, [load]);
  async function act(f: () => Promise<void>, msg: string) {
    try {
      await f();
      say(msg);
      await onChanged();
      load();
    } catch (e: any) {
      say(String(e), true);
    }
  }
  if (err) return <div className="field-group"><div className="group-title">기술</div><div className="muted small">{err}</div></div>;
  if (!t) return null;
  const shown = t.list.filter((x) => !q || x.name.includes(q) || x.id.toLowerCase().includes(q.toLowerCase()));
  const locked = t.list.filter((x) => !x.unlocked).map((x) => x.id);
  const unlockedCount = t.list.length - locked.length;
  const pct = t.list.length > 0 ? Math.round((unlockedCount / t.list.length) * 100) : 0;
  return (
    <div className="field-group">
      <div className="group-title">기술 <span className="range">{unlockedCount}/{t.list.length} 해금</span></div>
      <div className="tech-progress">
        <Gauge value={unlockedCount} max={Math.max(1, t.list.length)} tone="tech" label="기술 해금" />
        <span className="tech-progress-pct">{pct}%</span>
      </div>
      <div className="tech-points-bar">
        <label className="point-pill">
          <span>기술 포인트</span>
          <input type="number" min={0} value={points} onChange={(e) => setPoints(Number(e.target.value))} />
        </label>
        <label className="point-pill ancient">
          <span aria-hidden="true">★</span>
          <span>고대 기술 포인트</span>
          <input type="number" min={0} value={boss} onChange={(e) => setBoss(Number(e.target.value))} />
        </label>
        <button onClick={() => act(() => SetTechPoints(uid, points, boss), "기술 포인트 변경")}>포인트 적용</button>
        <button className="primary" onClick={() => act(() => SetTech(uid, locked, true), `${locked.length}개 해금`)} disabled={locked.length === 0}>전부 해금</button>
      </div>
      <input type="text" placeholder="기술 검색" value={q} onChange={(e) => setQ(e.target.value)} />
      <div className="tech-grid">
        {shown.map((x) => (
          <label
            key={x.id}
            className={`tech-node ${x.unlocked ? "unlocked" : "locked"} ${x.boss ? "ancient" : ""}`}
            title={x.id}
          >
            <input type="checkbox" checked={x.unlocked} onChange={(e) => act(() => SetTech(uid, [x.id], e.target.checked), `${x.name} ${e.target.checked ? "해금" : "잠금"}`)} />
            <span className="tech-lv">Lv{x.levelCap}</span>
            <span className="tech-name">{x.boss ? "★ " : ""}{x.name}</span>
            <span className="tech-state" aria-hidden="true">{x.unlocked ? "✓" : "🔒"}</span>
          </label>
        ))}
      </div>
    </div>
  );
}

export function ServerTab({ say, onChanged }: { say: Say; onChanged: () => Promise<void> }) {
  const [guilds, setGuilds] = useState<Guild[]>([]);
  const [issues, setIssues] = useState<string[] | null>(null);
  const [opts, setOpts] = useState<{ exists: boolean; settings: WorldOption[] } | null>(null);
  const [edits, setEdits] = useState<Record<string, unknown>>({});
  const load = useCallback(() => {
    Guilds().then(setGuilds).catch((e) => say(String(e), true));
    WorldOptions().then(setOpts).catch((e) => say(String(e), true));
  }, [say]);
  useEffect(load, [load]);
  async function act(f: () => Promise<unknown>, msg: string) {
    try {
      await f();
      say(msg);
      await onChanged();
      load();
    } catch (e: any) {
      say(String(e), true);
    }
  }
  async function saveOpts() {
    await act(async () => {
      await SetWorldOptions(edits);
      setEdits({});
    }, "월드 설정 변경");
  }
  return (
    <div className="editor wide">
      <div className="field-group">
        <div className="group-title">길드 <span className="range">{guilds.length}</span></div>
        <div className="hint">"N일 전 접속"은 월드 시계 기준입니다. 오래 안 들어온 플레이어는 플레이어 탭에서 지울 수 있습니다.</div>
        {guilds.map((g) => (
          <div key={g.id} className="guild-card">
            <div className="guild-head">
              <span className="guild-title">{g.name}</span>
              <span className="count-pill">{g.members.length}명</span>
            </div>
            <div className="guild-members">
              {g.members.map((m) => {
                const activity = m.days <= 6 ? "recent" : m.days <= 29 ? "away" : "stale";
                const dotCls = activity === "recent" ? "ok" : activity === "away" ? "warn" : "bad";
                return (
                  <div key={m.uid} className={`guild-member ${m.admin ? "is-admin" : ""}`}>
                    <span className="member-name">
                      {m.admin && <span aria-hidden="true">👑</span>}
                      {m.name}
                    </span>
                    <span className={`activity-pill ${activity}`}>
                      <span className={`dot ${dotCls}`} />
                      {m.days}일 전 접속
                    </span>
                    {!m.admin && <button className="ghost tiny" onClick={() => act(() => SetGuildAdmin(g.id, m.uid), `${m.name} 길드장 지정`)}>길드장으로</button>}
                    {guilds.length > 1 && (
                      <select value="" onChange={(e) => e.target.value && act(() => MoveToGuild(m.uid, e.target.value), `${m.name} 길드 이동`)}>
                        <option value="">다른 길드로…</option>
                        {guilds.filter((x) => x.id !== g.id).map((x) => <option key={x.id} value={x.id}>{x.name} ({x.members.length}명)</option>)}
                      </select>
                    )}
                  </div>
                );
              })}
            </div>
          </div>
        ))}
      </div>

      <div className="field-group">
        <div className="group-title">세이브 진단</div>
        <div className="hint">세이브 안에서 서로 어긋난 연결을 찾습니다. 없는 팰을 가리키는 보관함 칸, 길드 목록에서 빠진 팰, 개체 데이터가 없는 무기 같은 것들입니다. 찾기만 하고 고치지는 않습니다.</div>
        <div>
          <button onClick={() => Diagnose().then(setIssues).catch((e) => say(String(e), true))}>진단 실행</button>
        </div>
        {issues && (issues.length === 0 ? (
          <div className="status-banner ok">
            <span aria-hidden="true">✓</span>
            <span>문제 없음</span>
          </div>
        ) : (
          <ul className="diag-list">
            {issues.map((x, i) => (
              <li key={i} className="diag-item">
                <span className="diag-icon" aria-hidden="true">⚠</span>
                <span>{x}</span>
              </li>
            ))}
          </ul>
        ))}
      </div>

      <div className="field-group">
        <div className="group-title">월드 설정 (WorldOption.sav)</div>
        {!opts?.exists ? (
          <div className="muted small">이 월드에는 WorldOption.sav 가 없습니다. 데디케이티드 서버는 PalWorldSettings.ini 를 씁니다.</div>
        ) : (
          <>
            <div className="hint">
              위쪽은 게임의 월드 설정 화면에 있는 항목이고, 이름도 게임에 나오는 그대로입니다. 아래쪽은 화면에 없어서 서버 설정 파일로만 바꿀 수 있던 항목입니다.
              배율은 1 이 기본입니다. 이 세이브에 저장된 항목만 보이고, 이름에 마우스를 올리면 원래 설정 키가 나옵니다.
            </div>
            {[true, false].map((inGame) => (
              <div key={String(inGame)}>
                <div className="section-title">{inGame ? "게임 설정 화면 항목" : "서버 전용·기타"}</div>
                <div className="option-grid">
                  {opts.settings.filter((s) => s.inGame === inGame).map((s) => (
                    <OptionRow key={s.key} s={s} v={(edits[s.key] ?? s.value) as any} edited={s.key in edits} set={(x) => setEdits({ ...edits, [s.key]: x })} />
                  ))}
                </div>
              </div>
            ))}
            <button className="primary" disabled={Object.keys(edits).length === 0} onClick={saveOpts}>설정 적용</button>
          </>
        )}
      </div>
    </div>
  );
}

export function IconsDialog({ count, busy, onClose, run }: { count: number; busy: boolean; onClose: () => void; run: (f: () => Promise<number>) => Promise<void> }) {
  return (
    <Modal title="아이콘 준비" onClose={onClose}>
      <div className="modal-body stack-body">
        <div className="hint">
          팰과 아이템 그림은 포켓페어 저작물이라 에디터에 넣지 않았습니다. 그림이 없어도 모든 기능을 쓸 수 있고, 이름이 글자로만 나옵니다.
          아래 방법 중 하나로 내 PC에만 받아 두면 그림도 함께 나옵니다. 지금 {count > 0 ? <b>{count.toLocaleString()}개 있음</b> : "없음"}.
        </div>

        <div className="field-group">
          <div className="group-title">1. 게임 폴더에서 꺼내기 (추천)</div>
          <div className="hint">
            PC 에 설치된 팰월드의 게임 파일(<code>Pal-Windows.pak</code>)에서 아이콘을 직접 읽어 PNG 로 저장합니다.
            인터넷이 필요 없고, 게임을 업데이트한 뒤 다시 누르면 새 팰·아이템 그림도 생깁니다. 게임 파일은 읽기만 합니다.
            <br />
            누르면 폴더 선택 창이 뜹니다. <b>팰월드 설치 폴더</b>를 고르세요. 스팀이라면 보통
            <code>C:\Program Files (x86)\Steam\steamapps\common\Palworld</code> 입니다
            (스팀 → 팰월드 우클릭 → 관리 → 로컬 파일 보기로도 찾을 수 있습니다). 몇 초면 끝납니다.
          </div>
          <button
            className="primary"
            disabled={busy}
            onClick={() => run(async () => {
              const dir = await PickFolder();
              return dir ? ExtractIcons(dir) : 0;
            })}
          >
            게임 폴더 고르고 꺼내기
          </button>
        </div>

        <div className="field-group">
          <div className="group-title">2. 인터넷에서 내려받기</div>
          <div className="hint">
            게임이 이 PC 에 없을 때(예: 서버 세이브만 가져온 경우) 씁니다. 다른 세이브 에디터
            (palworld-save-pal) 의 공개 저장소에서 아이콘 폴더만 받아옵니다. 약 34MB, <b>git</b> 이 설치되어 있어야 하며
            최신 패치 그림은 빠져 있을 수 있습니다.
          </div>
          <button disabled={busy} onClick={() => run(FetchIcons)}>
            내려받기
          </button>
        </div>
        <div className="muted small">받은 그림은 에디터 실행 파일 옆 <code>assets\icons</code> 폴더에 저장됩니다.</div>
      </div>
    </Modal>
  );
}

function OptionRow({ s, v, edited, set }: { s: WorldOption; v: any; edited?: boolean; set: (x: unknown) => void }) {
  const def = s.choices.find((c) => c.value.endsWith(`::${s.default}`))?.label ?? (typeof s.default === "boolean" ? (s.default ? "켬" : "끔") : s.default);
  return (
    <label className={`option-row ${edited ? "edited" : ""}`}>
      <span className="option-name" title={s.key}>{s.label}</span>
      <span className="option-input">
        {s.type === "bool" ? (
          <input type="checkbox" checked={v} onChange={(e) => set(e.target.checked)} />
        ) : s.choices.length > 0 ? (
          <select value={v} onChange={(e) => set(e.target.value)}>
            {!s.choices.some((c) => c.value === v) && <option value={v}>{v}</option>}
            {s.choices.map((c) => <option key={c.value} value={c.value}>{c.label}</option>)}
          </select>
        ) : s.type === "enum" ? (
          <input type="text" value={v} onChange={(e) => set(e.target.value)} />
        ) : (
          <input
            type="number"
            step={s.type === "float" ? 0.1 : 1}
            min={s.min}
            max={s.max ?? undefined}
            value={s.type === "float" && typeof v === "number" ? +v.toFixed(4) : v}
            onChange={(e) => set(Number(e.target.value))}
          />
        )}
        <span className="muted small">
          {def !== null && def !== undefined && def !== "" ? `기본 ${def}` : ""}
          {s.max !== null ? ` · ${s.min}~${s.max}` : ""}
        </span>
      </span>
    </label>
  );
}
