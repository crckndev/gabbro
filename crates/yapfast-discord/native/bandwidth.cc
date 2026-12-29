/* How fast a stream may send, by Google congestion control: the controller in
 * the same libwebrtc archive Gabbro links already, and the one Discord's own
 * app shares screens with. It reads when each packet reached Discord's server,
 * to a quarter of a millisecond, and hears a queue growing on the way out
 * within a few frames, long before anybody's ping does. */
#include <stddef.h>
#include <stdint.h>

#include <deque>
#include <memory>
#include <utility>

#include "api/environment/environment.h"
#include "api/environment/environment_factory.h"
#include "api/transport/goog_cc_factory.h"
#include "api/transport/network_control.h"
#include "api/transport/network_types.h"
#include "api/units/data_rate.h"
#include "api/units/data_size.h"
#include "api/units/time_delta.h"
#include "api/units/timestamp.h"

namespace {

using webrtc::DataRate;
using webrtc::DataSize;
using webrtc::NetworkControlUpdate;
using webrtc::TimeDelta;
using webrtc::Timestamp;

}  // namespace

extern "C" {

/* What became of a packet: when it left and when it came, each in
 * microseconds on its own end's clock; `arrived_us` is negative for one that
 * didn't. */
struct yapfast_outcome {
  int64_t number;
  int64_t sent_us;
  int64_t arrived_us;
  /* The bytes on their way as it left, itself among them. */
  int64_t in_flight;
  int32_t bytes;
  /* Lost, and said so for the first time; or there after all. */
  int32_t news;
  /* The burst it was part of, or -1; how many packets and bytes that takes,
   * and how many bytes of it went before this one. */
  int32_t burst;
  int32_t burst_packets;
  int32_t burst_bytes;
  int32_t burst_before;
  int64_t burst_bps;
};

/* A burst asked for, at a rate not tried yet, to see whether the path carries
 * it. */
struct yapfast_burst {
  int32_t id;
  int32_t packets;
  int32_t bytes;
  int64_t bps;
};

struct yapfast_bandwidth {
  std::unique_ptr<webrtc::NetworkControllerInterface> controller;
  int64_t target_bps;
  std::deque<yapfast_burst> bursts;
};

/* The bit/s to send at now. */
int64_t yapfast_bandwidth_target(const yapfast_bandwidth *bandwidth) {
  return bandwidth->target_bps;
}

static void take(yapfast_bandwidth *bandwidth, const NetworkControlUpdate &update) {
  if (update.target_rate) bandwidth->target_bps = update.target_rate->target_rate.bps();
  for (const webrtc::ProbeClusterConfig &one : update.probe_cluster_configs) {
    yapfast_burst burst;
    burst.id = one.id;
    burst.packets = one.target_probe_count;
    burst.bytes = static_cast<int32_t>((one.target_data_rate * one.target_duration).bytes());
    burst.bps = one.target_data_rate.bps();
    bandwidth->bursts.push_back(burst);
  }
}

/* The next burst asked for, if there is one. */
int yapfast_bandwidth_burst(yapfast_bandwidth *bandwidth, yapfast_burst *burst) {
  if (bandwidth->bursts.empty()) return 0;
  *burst = bandwidth->bursts.front();
  bandwidth->bursts.pop_front();
  return 1;
}

static webrtc::TargetRateConstraints within(int64_t now_us, int64_t least, int64_t most) {
  webrtc::TargetRateConstraints constraints;
  constraints.at_time = Timestamp::Micros(now_us);
  constraints.min_data_rate = DataRate::BitsPerSec(least);
  constraints.max_data_rate = DataRate::BitsPerSec(most);
  return constraints;
}

yapfast_bandwidth *yapfast_bandwidth_new(int64_t now_us, int64_t least, int64_t start,
                                         int64_t most) {
  webrtc::NetworkControllerConfig config(webrtc::CreateEnvironment());
  config.constraints = within(now_us, least, most);
  config.constraints.starting_rate = DataRate::BitsPerSec(start);
  config.stream_based_config.at_time = Timestamp::Micros(now_us);
  /* A calm screen says little of what the path carries: it's tried now and
   * then, so a picture that gets busy has its rate at once. */
  config.stream_based_config.requests_alr_probing = true;
  config.stream_based_config.max_total_allocated_bitrate = DataRate::BitsPerSec(most);
  webrtc::GoogCcNetworkControllerFactory factory;
  auto made = std::make_unique<yapfast_bandwidth>();
  made->controller = factory.Create(std::move(config));
  if (!made->controller) return nullptr;
  made->target_bps = start;
  webrtc::NetworkAvailability up;
  up.at_time = Timestamp::Micros(now_us);
  up.network_available = true;
  take(made.get(), made->controller->OnNetworkAvailability(up));
  return made.release();
}

void yapfast_bandwidth_free(yapfast_bandwidth *bandwidth) { delete bandwidth; }

/* Keeps the rate between `least` and `most` from now on. */
void yapfast_bandwidth_bounds(yapfast_bandwidth *bandwidth, int64_t now_us, int64_t least,
                              int64_t most) {
  take(bandwidth, bandwidth->controller->OnTargetRateConstraints(within(now_us, least, most)));
  webrtc::StreamsConfig streams;
  streams.at_time = Timestamp::Micros(now_us);
  streams.requests_alr_probing = true;
  streams.max_total_allocated_bitrate = DataRate::BitsPerSec(most);
  take(bandwidth, bandwidth->controller->OnStreamsConfig(streams));
}

/* To be called every 25 ms or so, while there's something to send. */
void yapfast_bandwidth_tick(yapfast_bandwidth *bandwidth, int64_t now_us) {
  webrtc::ProcessInterval interval;
  interval.at_time = Timestamp::Micros(now_us);
  take(bandwidth, bandwidth->controller->OnProcessInterval(interval));
}

static webrtc::SentPacket packet(const yapfast_outcome &one) {
  webrtc::SentPacket sent;
  sent.send_time = Timestamp::Micros(one.sent_us);
  sent.size = DataSize::Bytes(one.bytes);
  sent.sequence_number = one.number;
  sent.data_in_flight = DataSize::Bytes(one.in_flight);
  if (one.burst >= 0) {
    sent.pacing_info =
        webrtc::PacedPacketInfo(one.burst, one.burst_packets, one.burst_bytes);
    sent.pacing_info.probe_cluster_bytes_sent = one.burst_before;
    sent.pacing_info.send_bitrate = DataRate::BitsPerSec(one.burst_bps);
  }
  return sent;
}

void yapfast_bandwidth_sent(yapfast_bandwidth *bandwidth, const yapfast_outcome *one) {
  take(bandwidth, bandwidth->controller->OnSentPacket(packet(*one)));
}

/* What the server said became of `count` packets; `in_flight` bytes are still
 * on their way. */
void yapfast_bandwidth_feedback(yapfast_bandwidth *bandwidth, int64_t now_us,
                                const yapfast_outcome *outcomes, size_t count, int64_t in_flight,
                                int64_t round_trip_us) {
  webrtc::TransportPacketsFeedback feedback;
  feedback.feedback_time = Timestamp::Micros(now_us);
  feedback.data_in_flight = DataSize::Bytes(in_flight);
  if (round_trip_us > 0) feedback.smoothed_rtt = TimeDelta::Micros(round_trip_us);
  feedback.packet_feedbacks.reserve(count);
  for (size_t i = 0; i < count; ++i) {
    const yapfast_outcome &one = outcomes[i];
    webrtc::PacketResult result;
    result.sent_packet = packet(one);
    if (one.arrived_us >= 0) {
      result.receive_time = Timestamp::Micros(one.arrived_us);
      result.reported_recovered_for_the_first_time = one.news != 0;
    } else {
      result.reported_lost_for_the_first_time = one.news != 0;
    }
    feedback.packet_feedbacks.push_back(std::move(result));
  }
  take(bandwidth, bandwidth->controller->OnTransportPacketsFeedback(std::move(feedback)));
}

/* The packets the server got and didn't get between two times. */
void yapfast_bandwidth_loss(yapfast_bandwidth *bandwidth, int64_t from_us, int64_t now_us,
                            uint64_t lost, uint64_t received) {
  webrtc::TransportLossReport report;
  report.receive_time = Timestamp::Micros(now_us);
  report.start_time = Timestamp::Micros(from_us);
  report.end_time = Timestamp::Micros(now_us);
  report.packets_lost_delta = lost;
  report.packets_received_delta = received;
  take(bandwidth, bandwidth->controller->OnTransportLossReport(report));
}

void yapfast_bandwidth_round_trip(yapfast_bandwidth *bandwidth, int64_t now_us,
                                  int64_t round_trip_us) {
  webrtc::RoundTripTimeUpdate update;
  update.receive_time = Timestamp::Micros(now_us);
  update.round_trip_time = TimeDelta::Micros(round_trip_us);
  take(bandwidth, bandwidth->controller->OnRoundTripTimeUpdate(update));
}

}  // extern "C"
