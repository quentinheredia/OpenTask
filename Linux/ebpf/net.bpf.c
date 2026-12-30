// Counts the TCP and UDP payload bytes each process sends and receives.
//
// The programs hang on kernel functions through BTF (fentry/fexit) and see
// only their arguments and return value, so one object file runs on x86_64
// and aarch64. Loaded by crates/sysmon-core/src/platform/linux_net.rs. Build
// with ./build.sh.

typedef unsigned char u8;
typedef unsigned short u16;
typedef unsigned int u32;
typedef unsigned long long u64;

#define SEC(name) __attribute__((section(name), used))
#define INLINE static __attribute__((always_inline))

// include/uapi/linux/bpf.h
#define BPF_MAP_TYPE_LRU_HASH 9
#define BPF_NOEXIST 1

static void *(*const bpf_map_lookup_elem)(void *map, const void *key) = (void *)1;
static long (*const bpf_map_update_elem)(void *map, const void *key, const void *value,
					 u64 flags) = (void *)2;
static u64 (*const bpf_get_current_pid_tgid)(void) = (void *)14;
static long (*const bpf_probe_read_kernel)(void *dst, u32 size, const void *src) = (void *)113;

struct bpf_map_def {
	u32 type;
	u32 key_size;
	u32 value_size;
	u32 max_entries;
	u32 map_flags;
};

struct traffic {
	u64 rx_bytes;
	u64 tx_bytes;
};

// By process id (tgid). When it is full the least recently used entry gives
// way, so exited processes need no cleaning up.
SEC("maps") struct bpf_map_def TRAFFIC = {
	.type = BPF_MAP_TYPE_LRU_HASH,
	.key_size = sizeof(u32),
	.value_size = sizeof(struct traffic),
	.max_entries = 16384,
};

INLINE int add(u32 pid, u64 rx_bytes, u64 tx_bytes)
{
	struct traffic *traffic = bpf_map_lookup_elem(&TRAFFIC, &pid);

	if (!traffic)
		return 0;
	if (rx_bytes)
		__sync_fetch_and_add(&traffic->rx_bytes, rx_bytes);
	if (tx_bytes)
		__sync_fetch_and_add(&traffic->tx_bytes, tx_bytes);
	return 1;
}

INLINE void count(u64 rx_bytes, u64 tx_bytes)
{
	u32 pid = bpf_get_current_pid_tgid() >> 32;
	struct traffic first = { .rx_bytes = rx_bytes, .tx_bytes = tx_bytes };

	if (add(pid, rx_bytes, tx_bytes))
		return;
	// Another thread may insert it in between; then add to that one.
	if (bpf_map_update_elem(&TRAFFIC, &pid, &first, BPF_NOEXIST))
		add(pid, rx_bytes, tx_bytes);
}

// `len` is a byte count, or zero or negative when nothing was transferred.
INLINE int received(u64 len)
{
	if ((int)len > 0)
		count((u32)len, 0);
	return 0;
}

INLINE int sent(u64 len)
{
	if ((int)len > 0)
		count(0, (u32)len);
	return 0;
}

// In each program `ctx` holds the function's arguments and then, for fexit,
// its return value.

// int tcp_sendmsg(struct sock *, struct msghdr *, size_t): IPv4 and IPv6.
SEC("fexit/tcp_sendmsg") int tcp_sendmsg(u64 *ctx)
{
	return sent(ctx[3]);
}

// void tcp_cleanup_rbuf(struct sock *, int copied): IPv4 and IPv6.
SEC("fentry/tcp_cleanup_rbuf") int tcp_cleanup_rbuf(u64 *ctx)
{
	return received(ctx[1]);
}

#define AF_INET6 10
// sock.__sk_common.skc_family follows the address pair, hash and port pair.
#define SKC_FAMILY_OFFSET 16

// int udp_sendmsg(struct sock *, struct msghdr *, size_t).
SEC("fexit/udp_sendmsg") int udp_sendmsg(u64 *ctx)
{
	u16 family = 0;

	// An IPv6 socket sending to an IPv4 address gets here through
	// udpv6_sendmsg, which counts it.
	bpf_probe_read_kernel(&family, sizeof(family), (const u8 *)ctx[0] + SKC_FAMILY_OFFSET);
	if (family == AF_INET6)
		return 0;
	return sent(ctx[3]);
}

// int udpv6_sendmsg(struct sock *, struct msghdr *, size_t).
SEC("fexit/udpv6_sendmsg") int udpv6_sendmsg(u64 *ctx)
{
	return sent(ctx[3]);
}

// void skb_consume_udp(struct sock *, struct sk_buff *, int len), called by
// udp_recvmsg and udpv6_recvmsg once per datagram delivered. Their own
// argument list changed in Linux 5.19; this one has not. `len` is negative
// when the datagram was only peeked at.
SEC("fentry/skb_consume_udp") int skb_consume_udp(u64 *ctx)
{
	return received(ctx[2]);
}

SEC("license") char LICENSE[] = "Dual MIT/GPL";
