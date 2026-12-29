/* One speaker's sound, from packets as the network brings them to 10 ms blocks
 * as the speakers ask for them, through NetEq: the jitter buffer in the same
 * libwebrtc archive Gabbro links already, and the one Discord's own app plays
 * its calls with. It learns how unevenly a speaker's packets come and waits as
 * long as that needs, stretches or squeezes the sound a little to get there,
 * and carries the voice on where a packet is missing. */
#include <stddef.h>
#include <stdint.h>
#include <string.h>

#include <memory>
#include <optional>
#include <utility>

#include "api/array_view.h"
#include "api/audio/audio_frame.h"
#include "api/audio_codecs/audio_decoder_factory_template.h"
#include "api/audio_codecs/opus/audio_decoder_opus.h"
#include "api/environment/environment.h"
#include "api/environment/environment_factory.h"
#include "api/neteq/default_neteq_controller_factory.h"
#include "api/neteq/neteq.h"
#include "api/neteq/neteq_controller.h"
#include "api/neteq/neteq_controller_factory.h"
#include "api/rtp_headers.h"
#include "modules/audio_coding/neteq/neteq_impl.h"

namespace {

using webrtc::NetEq;
using webrtc::NetEqController;

constexpr int kRate = 48000;
constexpr int kPayloadType = 120;

/* Discord gives its engine a "postpone decode level" of 100: once a speaker's
 * sound has run out, it starts again only when all of the delay it aims for
 * waits. libwebrtc's own starts again at half of it, and runs out sooner. */
constexpr size_t kPostponeDecodeLevel = 100;
/* As libwebrtc's DecisionLogic: the voice carried on has faded to half, and a
 * gap this long is a sender that started over. */
constexpr int kFaded = 16384 / 2;
constexpr size_t kStartsOverMs = 1000;

class Patient final : public NetEqController {
 public:
  explicit Patient(std::unique_ptr<NetEqController> inner) : inner_(std::move(inner)) {}

  void Reset() override { inner_->Reset(); }
  void SoftReset() override { inner_->SoftReset(); }
  NetEq::Operation GetDecision(const NetEqStatus& status, bool* reset_decoder) override {
    if (waits(status)) return NetEq::Operation::kExpand;
    return inner_->GetDecision(status, reset_decoder);
  }
  void RegisterEmptyPacket() override { inner_->RegisterEmptyPacket(); }
  void SetSampleRate(int hz, size_t samples) override {
    khz_ = static_cast<size_t>(hz) / 1000;
    inner_->SetSampleRate(hz, samples);
  }
  bool SetMaximumDelay(int ms) override { return inner_->SetMaximumDelay(ms); }
  bool SetMinimumDelay(int ms) override { return inner_->SetMinimumDelay(ms); }
  bool SetBaseMinimumDelay(int ms) override { return inner_->SetBaseMinimumDelay(ms); }
  int GetBaseMinimumDelay() const override { return inner_->GetBaseMinimumDelay(); }
  void ExpandDecision(NetEq::Operation operation) override { inner_->ExpandDecision(operation); }
  void AddSampleMemory(int32_t value) override { inner_->AddSampleMemory(value); }
  int TargetLevelMs() const override { return inner_->TargetLevelMs(); }
  int UnlimitedTargetLevelMs() const override { return inner_->UnlimitedTargetLevelMs(); }
  std::optional<int> PacketArrived(int hz, bool update, const PacketArrivedInfo& info) override {
    return inner_->PacketArrived(hz, update, info);
  }
  bool PeakFound() const override { return inner_->PeakFound(); }
  int GetFilteredBufferLevel() const override { return inner_->GetFilteredBufferLevel(); }
  void set_sample_memory(int32_t value) override { inner_->set_sample_memory(value); }
  size_t noise_fast_forward() const override { return inner_->noise_fast_forward(); }
  size_t packet_length_samples() const override { return inner_->packet_length_samples(); }
  void set_packet_length_samples(size_t value) override {
    inner_->set_packet_length_samples(value);
  }
  void set_prev_time_scale(bool value) override { inner_->set_prev_time_scale(value); }

 private:
  bool waits(const NetEqStatus& status) const {
    if (status.last_mode != NetEq::Mode::kExpand || status.play_dtmf || !status.next_packet ||
        status.next_packet->is_cng || status.packet_buffer_info.dtx_or_cng) {
      return false;
    }
    if (status.expand_mutefactor >= kFaded ||
        status.generated_noise_samples > kStartsOverMs * khz_) {
      return false;
    }
    const size_t wanted =
        static_cast<size_t>(inner_->TargetLevelMs()) * khz_ * kPostponeDecodeLevel / 100;
    return status.packet_buffer_info.span_samples_wait_time < wanted;
  }

  const std::unique_ptr<NetEqController> inner_;
  size_t khz_ = kRate / 1000;
};

class Controllers final : public webrtc::NetEqControllerFactory {
 public:
  std::unique_ptr<NetEqController> Create(const webrtc::Environment& env,
                                          const NetEqController::Config& config) const override {
    return std::make_unique<Patient>(inner_.Create(env, config));
  }

 private:
  const webrtc::DefaultNetEqControllerFactory inner_;
};

/* The clock, settings and decoders every speaker shares, made once. */
struct Shared {
  webrtc::Environment env = webrtc::CreateEnvironment();
  Controllers controllers;
  webrtc::scoped_refptr<webrtc::AudioDecoderFactory> decoders =
      webrtc::CreateAudioDecoderFactory<webrtc::AudioDecoderOpus>();
};

const Shared& shared() {
  static const Shared* made = new Shared();
  return *made;
}

}  // namespace

extern "C" {

struct yapfast_playout {
  std::unique_ptr<NetEq> buffer;
  webrtc::AudioFrame frame;
};

/* What a speaker's playout did since it started, in samples of each channel
 * unless it says otherwise. */
struct yapfast_playout_stats {
  uint64_t played;
  uint64_t concealed;
  uint64_t silent;
  uint64_t concealments;
  uint64_t slowed;
  uint64_t hurried;
  uint64_t waited_ms;
  uint64_t waited_for;
  uint64_t discarded;
  uint64_t flushes;
  uint32_t interruptions;
  uint32_t interrupted_ms;
  uint32_t target_ms;
  uint32_t waiting_ms;
};

/* Room for one speaker, in stereo, whose sound always waits at least `least_ms`;
 * null if it couldn't be made. */
yapfast_playout *yapfast_playout_new(int least_ms) {
  const Shared &all = shared();
  NetEq::Config config;
  config.sample_rate_hz = kRate;
  config.enable_muted_state = true;
  config.min_delay_ms = least_ms;
  auto buffer = std::make_unique<webrtc::NetEqImpl>(
      config, webrtc::NetEqImpl::Dependencies(all.env, config, all.decoders, all.controllers));
  if (!buffer->RegisterPayloadType(
          kPayloadType, webrtc::SdpAudioFormat("opus", kRate, 2, {{"stereo", "1"}}))) {
    return nullptr;
  }
  auto made = std::make_unique<yapfast_playout>();
  made->buffer = std::move(buffer);
  return made.release();
}

void yapfast_playout_free(yapfast_playout *playout) { delete playout; }

/* Takes an Opus packet as it came. 0 if it was taken. */
int yapfast_playout_insert(yapfast_playout *playout, uint32_t ssrc, uint16_t sequence,
                           uint32_t timestamp, const uint8_t *data, size_t length) {
  webrtc::RTPHeader header;
  header.payloadType = kPayloadType;
  header.sequenceNumber = sequence;
  header.timestamp = timestamp;
  header.ssrc = ssrc;
  return playout->buffer->InsertPacket(header,
                                       webrtc::ArrayView<const uint8_t>(data, length));
}

/* The next 10 ms, `samples` for each of two channels in `pcm`, interleaved: 1
 * when there's something to hear, 0 when there's nothing and `pcm` is left as
 * it was, -1 when it failed. */
int yapfast_playout_take(yapfast_playout *playout, int16_t *pcm, size_t samples) {
  bool muted = false;
  if (playout->buffer->GetAudio(&playout->frame, &muted) != NetEq::kOK) return -1;
  const webrtc::AudioFrame &frame = playout->frame;
  if (muted || frame.muted()) return 0;
  if (frame.samples_per_channel_ != samples || frame.num_channels_ < 1 ||
      frame.num_channels_ > 2) {
    return -1;
  }
  const int16_t *data = frame.data();
  if (frame.num_channels_ == 2) {
    memcpy(pcm, data, samples * 2 * sizeof(int16_t));
  } else {
    for (size_t at = 0; at < samples; ++at) pcm[2 * at] = pcm[2 * at + 1] = data[at];
  }
  return 1;
}

void yapfast_playout_read(const yapfast_playout *playout, yapfast_playout_stats *out) {
  const webrtc::NetEqLifetimeStatistics all = playout->buffer->GetLifetimeStatistics();
  const webrtc::NetEqOperationsAndState state = playout->buffer->GetOperationsAndState();
  out->played = all.total_samples_received;
  out->concealed = all.concealed_samples;
  out->silent = all.silent_concealed_samples;
  out->concealments = all.concealment_events;
  out->slowed = all.inserted_samples_for_deceleration;
  out->hurried = all.removed_samples_for_acceleration;
  out->waited_ms = all.jitter_buffer_delay_ms;
  out->waited_for = all.jitter_buffer_emitted_count;
  out->discarded = all.packets_discarded;
  out->flushes = state.packet_buffer_flushes;
  out->interruptions = static_cast<uint32_t>(all.interruption_count);
  out->interrupted_ms = static_cast<uint32_t>(all.total_interruption_duration_ms);
  out->target_ms = static_cast<uint32_t>(playout->buffer->TargetDelayMs());
  out->waiting_ms = static_cast<uint32_t>(state.current_buffer_size_ms);
}

}  // extern "C"
