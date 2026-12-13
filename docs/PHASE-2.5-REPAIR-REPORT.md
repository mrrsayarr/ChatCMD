# ChatCMD Phase 2.5 — MCP ve görev güvenilirliği

13 Aralık 2026 · Windows · **PARTIAL**

## Başlangıç ve kapsam

`C:/Users/msy/Documents/ChatCMD` deposu, `main`, HEAD `e604ac8cb53322082887f97efdcdd647193de768`. Başlangıçta 95 izlenen dosyada değişiklik ve 71 izlenmeyen yol vardı. Önceki çalışma ağacının dosyaları ve SHA-256 envanteri `target/phase25-backup-20261213-131948/{before.zip,manifest.json}` altında doğrulandı. Önceki 2.3.3 test ikilisi aynı klasörde `chat-cmd-client.exe` olarak korundu. Geri dönüşte yalnız ilgili dosyaları envanterle karşılaştırın. Bu arşiv kullanıcı veritabanı yedeği içermez.

Başlangıçta 8080 üzerinde çalışan ChatCMD sunucusu saptanmadı. Kurulu çalıştırılabilir dosya ve yüklü Chrome uzantısının aynı kaynak revizyonundan geldiği doğrulanamadı. Kaynak manifesti 0.1.21, köprü protokolü 2. Yerel kayıtlar Codex ve OpenCode profillerinin etkin olduğunu gösteriyordu. İstemcide kayıtlı bir profil tek başına çalışan sunucu kanıtı sağlamıyor.

İnceleme Codex dosya ve terminal araçları, Git, salt okunur SQLite sorguları, Cargo, Node ve izole Chrome ile yürütüldü. Üretim veritabanına, yetkilere, kurulu uzantıya ve Secure MCP Tunnel bağlantılarına yazılmadı. Yerel testler yeni portlar, yeni kimlikler ve ayrı SQLite dosyaları kullandı. Test profillerinin erişim bilgilerini ve ham günlüklerini paylaşmayın.

## Kanıt ve düzeltmeler

| Alan | Önce | Sonra |
|---|---|---|
| OpenCode | Aynı Code Mode çağrısında senkronizasyondan sonra kimliksiz `fs_list` reddedildi. İki görev açık kaldı. | Kimliksiz çağrı reddediliyor. Senkronizasyon yanıtındaki `nextCallContext` ile aynı tur devam ediyor. Tek görev ve tek finalizer. |
| Doğru kimlikler | Önceki ikilide de iki istemci doğru kimliklerle çalışıyordu. | Mevcut üst düzey `taskId` ve `turnId` alanları korundu. Yeni nesne bu iki alanı birlikte taşır. |
| Diagnostics | Çözümlemeden önce kopyalanmış bağlam, başarılı ilk çağrıda boş görev ve tur. Hata açıklaması tarayıcıya yönlendiriyordu. | Çözülen kimlikler, isteğe özel kayıt, giriş alanlarının varlığı, özetlenmiş taşıma ve mantıksal oturum referansları. Ayrı senkronizasyon ve başlangıç açıklamaları. |
| Eksik finalizer | Görev kesildikten sonra etkin oturum işaretçisi ve çalışan oturum satırları kalabiliyordu. | Watchdog işlemi görev ve oturum durumunu birlikte güncelliyor. Geç gelen geçerli finalizer için test var. |
| Git | Kilit testi yanlış aşamayı, eski kapsam testi otomatik hazırlamanın reddini bekliyordu. | `033789b` ile gelen açık `all=true` davranışı korundu. Şema ve Vietnamca belge güncellendi. Önizleme sonrası değişen dosya reddi, kilit içeriği ve indeks korunması denetleniyor. |

Eski olaylarda dört `fs_list` ve iki `command_run` senkronizasyon reddi görüldü. Aynı ajan altında başarılı senkronizasyon ile sonraki çağrıların görev, tur ve mantıksal oturumları farklıydı. Bu kayıtlar istemcinin her ham istekte hangi alanı gönderdiğini göstermiyordu. Kimliklerin atlanması izole çalışmada hatayı üretmek için yeterliydi. Geçmişteki tüm kesintilerin veya `fs_read_text` şikâyetinin aynı nedenden kaynaklandığı kanıtlanmadı.

Akışlar ve testler [MCP senkronizasyonu](MCP-SYNCHRONIZATION.md) ile [görev kurtarma](TASK-LIFECYCLE-RECOVERY.md) belgelerindedir.

## Dosya dizini

- `src/runtime_host/identity*.rs`, `user_message*.rs` ve ilgili testler kimlik seçimi, kullanıcı mesajı doğrulaması ve erken çağrıların etkilerini kapsar.
- `src/runtime_host/persistence.rs`, `persistence/{calls,sessions}.rs`, `telemetry_persistence.rs` ve `operational_telemetry_tests.rs` çağrı, oturum, sonuç ve korelasyon kayıtlarını kapsar.
- `src/runtime_host/activity_control.rs`, `finalization_watchdog*.rs` ve testleri görev sahipliği ve kesinti durumlarını kapsar.
- `web/src/pages/DiagnosticEvidence.tsx` ve `web/src/test/diagnosticsCenter.test.tsx` mevcut Diagnostics sayfasında hata açıklamalarını sınar. `crates/chatcmd-mcp/src/tool_args/basic.rs`, `docs/mcp_method.md` ve `crates/chatcmd-runtime/tests/{git_commit_scope.rs,adversarial_filesystem/git_cases.rs}` Git sözleşmesiyle ilgilidir.
- `scripts/phase25-clients.cjs`, `phase22-opencode.cjs`, `phase22-live.cjs` ve `phase233-recovery.cjs` yerel kabul ve zaman ölçümlerini yürütür. `target/phase25-*` geçici test, derleme, rapor ve geri dönüş dosyalarıdır. `target/phase23-*` ve `target/phase233-*` mevcut test betiklerinin izole çalışma alanlarıdır.

## Tekrarlanabilir kabul

Node 24+, yerel OpenCode ve Codex CLI, Chrome ve önceki tarayıcı testlerinin Playwright bağımlılığı gerekir. Aşağıdaki komutlar depo kökünde yalnız test verisi oluşturur. Sunucuyu kullanıcı profiliyle başlatmayın.

```powershell
npm --prefix web run build -- --outDir ../target/phase25-web-dist
cargo build --locked --bin chat-cmd-client --target-dir target/phase25-build --config profile.dev.debug=0
$binary = 'target/phase25-build/debug/chat-cmd-client.exe'
$env:CHATCMD_TEST_WEB_DIST = 'target/phase25-web-dist'
node scripts/phase25-clients.cjs $binary recover explicit codex reconnect ui npm
node scripts/phase22-live.cjs $binary --diagnostics --browser --bench
node scripts/phase22-live.cjs $binary --phase233
```

OpenCode 2.5.1 gerçek Code Mode üzerinden MCP çağırdı. Yerel test sağlayıcısı sabit araç çağrısını belirledi. Codex CLI 0.171.0 gerçek app-server, geçici iş parçacığı ve `mcpServer/tool/call` kullandı. Her iki istemcide de test mesajı aktarıldı, rastgele içerik eşitliği ve Node çıktısı denetlendi. İzole istemci profili üç işlem için yetkilendirildi. Yerel sunucunun katalogda 63 araç tanıtması yürütme yetkisini göstermiyor. Kısıtlı stdio alt ajan geçidi ayrıca sınandı.

Harici model çıkarımı, kullanıcının günlük istemci oturumu veya gerçek bir ChatGPT alt ajanı bu yöntemlerle kanıtlanamaz. OpenCode üzerinden `opencode/subq-savant-1.4-free` mimari görüş isteği `provider.free-limit` ile sonuçlandı. Model yanıtı alınmadı. Ücretli sağlayıcıya geçilmedi.


## Devam doğrulaması (2026-12-13, Phase 2.5 continuation)

### Başlangıç durumu ve kurtarma

- Depo: `C:/Users/msy/Documents/ChatCMD`, `main`, HEAD `e604ac8cb53322082887f97efdcdd647193de768`.
- Devam oturumu başında `git status` 186 kayıt gösterdi (izlenen değişiklikler + izlenmeyen dosyalar). Hiçbir değişiklik stash/reset/clean edilmedi.
- Checkpoint `target/phase25-backup-20261213-131948/` mevcut: `before.zip` (546.168 bayt), `manifest.json` (18.778 bayt), korunan önceki `chat-cmd-client.exe`.
- Manifest 166 dosya içeriyor. Güncel çalışma ağacıyla karşılaştırmada: **155 aynı, 11 değişmiş, 0 eksik**. Değişen 11 dosya Phase 2.5 sırasında checkpoint sonrası bilinçli olarak güncellenen dosyalardır. Checkpoint bütünlüğü doğrulandı; körlemesine geri yükleme yapılmadı.

### Tamamlanmamış değişikliklerin onarımı

- `src/runtime_host/finalization_watchdog_no_turn_tests.rs`: eksik `serde_json::Value` importu ve kullanılmayan `RuntimeHost` importu düzeltildi. Bu, önceki oturumun derlenmeyen test dosyasıydı.
- `src/runtime_host/user_message_path_scope_tests.rs`: kullanılmayan `sqlx::Row` importu kaldırıldı.
- `crates/chatcmd-runtime/src/filesystem_atomic_writer.rs`: eşzamanlı `expectedVersion` yazarlarının ikisinin de commit etmesine izin veren süreç içi yarış düzeltildi. Sürüm yeniden kontrolü ve commit artık yalnız `expectedVersion` verildiğinde kısa süreli bir mutex ile serileştirilir. `adversarial_filesystem` üç ardışık çalıştırmada **12 passed / 0 failed** verdi; önce iki yazar da başarılı oluyordu (`left=2`, `right=1`).

### Senkronizasyon doğrulaması

İzole, gerçek ChatCMD sunucusu ve gerçek OpenCode CLI üzerinde:

```powershell
node scripts/phase25-clients.cjs target/debug/chat-cmd-client.exe recover explicit
```

Sonuçlar:

- `recover`: senkronizasyonsuz `fs_list` **`user_message_sync_required`** ile reddedildi; ardından `nextCallContext` kullanılarak `fs_list`, `fs_read_text`, `command_run` başarılı; `agent_turn_complete` kabul edildi.
- `explicit`: tüm çağrılar başarılı; aynı görev/tur kimliği kullanıldı.
- Her iki modda: **tek mantıksal kimlik, tek transport, tek görev, görev durumu `completed`**.
- `nextCallContext` tam olarak `{taskId, turnId}` (iki anahtar) döndü ve sonraki çağrılara spread edildi.
- Yeniden başlatma sonrası **2 finalizer korundu**.
- `command_run` çıktısı gerçek Node sürümüyle eşleşti.

Bu, LEVEL 4 (çalışan ChatCMD) + OpenCode CLI istemcisi kanıtıdır. Kullanıcının gerçek OpenCode MCP bağlantısı ise aşağıdaki nedenle çalıştırılamadı.

### Gerçek OpenCode MCP bağlantısı

Bu oturumda ChatCMD MCP araçları Code Mode kataloğunda görünmesine rağmen sunucuya yapılan çağrı:

**`ECONNREFUSED: Unable to connect. Is the computer able to access the url?`**

ile başarısız oldu. Yani yapılandırılmış ChatCMD MCP sunucusu çalışmıyor. Bu nedenle gerçek OpenCode bağlantısı üzerinden `agent_user_message`, `fs_list`, `fs_read_text`, `command_run` çağrıları **BLOCKED**; başarı iddia edilmedi. Sunucuyu kullanıcının canlı veritabanıyla başlatmak veri güvenliği sözleşmesine aykırı olduğu için yapılmadı.

### Finalizer regresyonları

- Ana binary: **364 passed, 0 failed, 1 ignored**.
- `runtime_host::finalization_watchdog`: **21 passed**.
- `runtime_host::identity`: **34 passed**.
- `runtime_host::persistence`: **3 passed**.
- `runtime_host::user_message`: **43 passed, 1 ignored**.
- Eksik finalizer → `interrupted` + oturum temizliği; geç finalizer kazanır; tekrarlı finalizer tek tamamlanma; watchdog/finalizer yarışı tek terminal sonuç; durdurulmuş görev yeniden açılmaz.

### Diagnostics ve Git regresyonları

- Web hedefli Diagnostics testleri: **28 passed** (`diagnosticsCenter`, `taskTimeline`, `diagnosticsData`).
- Tüm web paketi: **286 passed, 0 failed** (43 dosya). Önceki `compactUi` baseline hataları artık görülmüyor.
- `tsc -b`: PASS. Production build: PASS (mevcut chunk-size uyarısı).
- `git_commit_scope`: **13 passed**.
- `adversarial_filesystem`: **12 passed, 2 ignored**.
- `chatcmd-storage`: tüm test ikilileri geçti.

### Windows uyumluluğu

- `project_context::tests::root_manifest_symlink_is_skipped_without_reading_or_hashing_external_content` Windows symlink ayrıcalığı (hata 1314) nedeniyle hâlâ başarısız. Güvenlik kontrolü zayıflatılmadı ve yönetici yükseltmesi istenmedi.
- `command_run` `npm` çözümlemesi daha önceki PATH/PATHEXT düzeltmesiyle çalışıyor; bu devam oturumunda `npm.cmd` doğrudan kullanılan kabul betiği üzerinden geçti.

### Kalan engeller ve sonraki adımlar

1. Kullanıcının gerçek ChatCMD MCP sunucusunu çalışır duruma getirip gerçek OpenCode bağlantısı üzerinden kabulü tekrarlamak (bu oturumda `ECONNREFUSED`).
2. Gerçek ChatGPT/browser extension alt ajan yürütmesi ayrı bir entegrasyon engeli olarak duruyor.
3. Windows symlink testi için Developer Mode veya ayrıcalıklı CI ortamı.
4. Kullanıcı onayı olmadan canlı veritabanına test verisi yazmamak.

### Durum

Kaynak ve test düzeyi: **PASS**. Gerçek OpenCode MCP bağlantısı: **BLOCKED**. Genel: **PARTIAL**.

## Phase 2.5.1 runtime aktivasyonu ve gerçek OpenCode MCP kabulü (2026-12-13)

### Ortam ve yapılandırma

- OpenCode MCP yapılandırması: `chatcmd` remote, `http://127.0.0.1:8080/mcp/<redacted>`. Token rapora yazılmadı.
- Başlangıçta 8080 üzerinde dinleyen ChatCMD yoktu; bağlantı `ECONNREFUSED` veriyordu.
- Kurulu ayrı bir ChatCMD çalıştırılabilir dosyası bulunamadı. Kaynak ağacındaki doğrulanmış binary kullanıldı.
- Kullanıcının gerçek veritabanı: `%LOCALAPPDATA%\ChatCmdClient\data\chatcmd.db` (schema 27, integrity ok, 5 görev, 52 timeline olayı, 3 ajan, 1 alt ajan).

### Yedek ve geri dönüş

- Tutarlı yedek: `%LOCALAPPDATA%\ChatCmdClient\rollback\phase251-20261213-140736\chatcmd.db` (`VACUUM INTO`, 1.654.784 bayt).
- Yedek doğrulaması: schema 27, `integrity_check=ok`, görev/timeline/ajan/alt ajan sayıları kaynakla aynı.
- Kaynak DB SHA-256 yedek öncesi ve sonrası aynı: `946D579689D977938CB591CA6DA8E6A3A0A3EF68718BF33ACD346E72CAEC7DF5`.
- Geri dönüş: ChatCMD'yi durdurup yedek dosyayı eski yoluna kopyalamak; mevcut `rollback\phase231-*\chat-cmd-client.exe` ikilisi de korunuyor.

### Aktive edilen build

- `C:\Users\msy\Documents\ChatCMD\target\debug\chat-cmd-client.exe`, sürüm 0.1.0, 44.916.736 bayt, 13.12.2026 13:58:39.
- HEAD `e604ac8` + doğrulanmış Phase 2.5 çalışma ağacı değişiklikleri; `cargo build --bin chat-cmd-client` güncel dedi.
- Çalışma dizini: depo kökü. Port 8080, bind 127.0.0.1. PID 19028.
- `/api/ping` ve `/api/health` yanıt verdi. OpenCode istemcisi yeniden başlatılmadan sonraki MCP çağrısı bağlandı.

### Gerçek OpenCode MCP kabul kanıtı

Geçerli kullanıcı mesajı OpenCode'un kendi oturum deposundan salt okunur alındı ve `agent_user_message`'a aynen iletildi (uydurulmadı). Aynı oturumda:

| Çağrı | Sonuç |
| --- | --- |
| `agent_user_message` | `nextCallContext` mevcut; anahtarlar tam olarak `taskId`, `turnId` |
| `fs_list` | PASS |
| `fs_read_text` | PASS, 10.833 karakter |
| `command_run` `node --version` | PASS, `terminalState=exited`, exit 0, `v26.13.1` |
| `agent_turn_complete` | `accepted=true`, `status=completed` |

Kullanılan kimlikler: `task-01bbfae3-427a-57f2-bbdd-b4971299525c`,
`turn-14040fd2-0fec-503a-a057-173fdc8cbd2e`. Tüm çağrılar aynı çifti kullandı.

### Finalizer ve Diagnostics korelasyonu

- Görev `completed`; MCP completion olayı **1**, `autoFinalized` olayı **0**, quality olayı **1**.
- Kullanıcı mesajı olayı **1**; tool_call/tool_result çiftleri `agent_user_message`, `fs_list`, `fs_read_text`, `command_run`, `agent_turn_complete` için birer kez.
- `telemetry_events`: aynı task/turn için **5 tool_call, hepsi success**.
- Alt ajan yok; görev `interrupted` veya takılı değil.
- Gözlem: normal tamamlanmadan sonra `active_session_id` ve ilgili `task_sessions` satırı `running` kalıyor. Bu, aynı konuşmanın sonraki turu için oturumu koruyan mevcut tasarım gibi görünüyor; kesinti durumundaki gibi takılı görev oluşturmuyor. Bu fazda değiştirilmedi.

### Sürümler ve kalan engeller

- Runtime sürümü: 0.1.0. Kaynak extension manifesti: 0.1.21 (kurulu extension bu fazda doğrulanmadı ve değiştirilmedi).
- MCP bağlantısı: **çalışıyor**.
- Ayrı engel: gerçek ChatGPT/browser extension üzerinden alt ajan yürütmesi bu fazın dışında ve hâlâ ayrı doğrulama gerektiriyor.
- GUI parolası bilinmediği için web Diagnostics sayfası bu fazda tarayıcıda açılmadı; korelasyon SQLite üzerinden doğrulandı.

### Durum

Runtime aktivasyonu ve gerçek OpenCode MCP dosya/terminal çağrıları: **PASS**.

## Son doğrulama

- Son test ikilisi target/phase25-verified.exe (0.1.0, SHA-256 başlangıcı 1bd159f734b0). Son kontrolde çalışan target/debug/chat-cmd-client.exe farklıydı (202559ff2249). Kurulu sürüm değiştirilmedi. Kod ve test görevleri iki Luna çalışanına ayrıldı. Windows ön incelemesi Terra ile yapıldı.
- Altı istemci senaryosu tamamlandı. OpenCode ve Codex tam diziyi çalıştırdı. Kimliksiz çağrı reddedildikten sonra tek görev sürdü. Yeni Codex sürecinde iki taşıma, tek mantıksal oturum görüldü. Chrome görev ilerlemesi, sonuç ve yenileme, npm.cmd prefix ve yeniden başlatmadan sonra altı finalizer doğrulandı.
- Chrome Diagnostics beş bölüm ve üç ekran genişliğinde geçti. Tanılama WebSocket bağlantısı 836 ms içinde yenilendi. Betikli işçilerde iki çocuk, izin reddi, atanma, okuma, finalizer, üst göreve birebir teslim ve yeniden başlatma doğrulandı. Gerçek ChatGPT alt sekmesi ve kurulu uzantının yeniden bağlanması doğrulanmadı.
- Alt görev başlatma 77–93 ms. Betikli çocuklar için kuyruk 404/1242 ms, ilk araç 407/1245 ms. İşçiler sırayla çağrıldı. İkinci ölçüm test sırasını da içerir. agent_subagent_wait için grup başına 40 çağrıda önce ve sonra p95 boşta 52,9 → 56,9 ms, eşzamanlı Diagnostics okumalarında 62,4 → 58,2 ms. Tek koşudan hız kazancı çıkarılamaz.
- Çalışan süreçte watchdog 100 satırlık sayfaları tarıyor. Tursuz, hareketsiz ve güvenle eşleştirilebilen görevler stale_task_without_turn ile kesiliyor. Gerçek başlangıç kodu ise chatcmd-storage/src/repository.rs içinde çalışan görevleri önceden kesiyor. İlk denemenin kopyasında iki kesinti ve iki korunmuş tamamlanma görüldü. Bu yol watchdog olayı üretmedi.

Son ayrı testlerde uygulama 365 başarılı, 1 atlanan. MCP ve runtime 343 başarılı, 3 başarısız, 14 atlanan. Web 286, Chrome uzantısı 256, kısıtlı geçit 3 başarılı. Windows 1314 üç symlink testinin kurulumunu engelledi. Hiçbiri kapatılmadı. Yoğun paralel çalışmada iki SQLite havuz zaman aşımı görüldü. Dört test iş parçacığında tüm uygulama testleri geçti. Dolu portta yeni örnek 10048 ile çıktı. Çalışan ikili için yazma tanıtıcısı reddedildi. Yerinde değiştirme denenmedi.

Referans kayıtları target/phase25-last.log, phase25-crates.log, phase25-verified-{cli,diag,gateway}.log ve phase25-bench-before.log dosyalarındadır. Ham veriler yerel kalmalıdır.
