#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

#if defined(__APPLE__)
#include <mach/mach.h>
#include <mach/processor_info.h>
#include <sys/mount.h>
#include <sys/sysctl.h>
#else
#include <sys/statvfs.h>
#include <sys/sysinfo.h>
#endif

float nk_cpu_usage(void) {
#if defined(__APPLE__)
    static uint64_t previous_total;
    static uint64_t previous_idle;
    processor_info_array_t cpu_load = NULL;
    mach_msg_type_number_t cpu_load_count = 0;
    natural_t cpu_count = 0;
    mach_port_t host = mach_host_self();
    kern_return_t result = host_processor_info(host, PROCESSOR_CPU_LOAD_INFO,
        &cpu_count, &cpu_load, &cpu_load_count);
    mach_port_deallocate(mach_task_self(), host);
    if (result != KERN_SUCCESS || cpu_count == 0) return 0.0f;

    uint64_t total = 0;
    uint64_t idle = 0;
    for (natural_t cpu = 0; cpu < cpu_count; cpu++) {
        processor_cpu_load_info_t load =
            (processor_cpu_load_info_t)(cpu_load + cpu * CPU_STATE_MAX);
        for (int state = 0; state < CPU_STATE_MAX; state++) {
            total += load->cpu_ticks[state];
        }
        idle += load->cpu_ticks[CPU_STATE_IDLE];
    }
    vm_deallocate(mach_task_self(), (vm_address_t)cpu_load,
        (vm_size_t)cpu_load_count * sizeof(integer_t));
#else
    static uint64_t previous_total;
    static uint64_t previous_idle;
    FILE *stats = fopen("/proc/stat", "r");
    if (!stats) return 0.0f;
    char label[8];
    unsigned long long user = 0;
    unsigned long long nice = 0;
    unsigned long long system = 0;
    unsigned long long idle_ticks = 0;
    unsigned long long iowait = 0;
    unsigned long long irq = 0;
    unsigned long long softirq = 0;
    unsigned long long steal = 0;
    int fields = fscanf(stats, " %7s %llu %llu %llu %llu %llu %llu %llu %llu",
        label, &user, &nice, &system, &idle_ticks, &iowait, &irq, &softirq, &steal);
    fclose(stats);
    if (fields < 5) return 0.0f;
    uint64_t total = user + nice + system + idle_ticks + iowait + irq + softirq + steal;
    uint64_t idle = idle_ticks + iowait;
#endif

    if (previous_total == 0 || total <= previous_total || idle < previous_idle) {
        previous_total = total;
        previous_idle = idle;
        return 0.0f;
    }
    uint64_t elapsed = total - previous_total;
    uint64_t idle_elapsed = idle - previous_idle;
    previous_total = total;
    previous_idle = idle;
    if (idle_elapsed > elapsed) return 0.0f;
    return (float)(elapsed - idle_elapsed) * 100.0f / (float)elapsed;
}

void nk_mem_info(unsigned long long *used, unsigned long long *total) {
#if defined(__APPLE__)
    uint64_t physical = 0;
    size_t physical_size = sizeof(physical);
    vm_statistics64_data_t vmstat;
    mach_msg_type_number_t count = HOST_VM_INFO64_COUNT;
    mach_port_t host = mach_host_self();
    kern_return_t result = host_statistics64(host, HOST_VM_INFO64,
        (host_info64_t)&vmstat, &count);
    mach_port_deallocate(mach_task_self(), host);
    if (sysctlbyname("hw.memsize", &physical, &physical_size, NULL, 0) != 0 ||
        result != KERN_SUCCESS) {
        *used = 0;
        *total = 0;
        return;
    }
    uint64_t page_size = 0;
    size_t page_size_len = sizeof(page_size);
    if (sysctlbyname("vm.pagesize", &page_size, &page_size_len, NULL, 0) != 0) {
        page_size = 4096;
    }
    uint64_t free_bytes = (uint64_t)vmstat.free_count * page_size;
    uint64_t inactive_bytes = (uint64_t)vmstat.inactive_count * page_size;
    *total = (unsigned long long)physical;
    *used = physical > free_bytes + inactive_bytes ?
        (unsigned long long)(physical - free_bytes - inactive_bytes) : 0;
#else
    struct sysinfo info;
    if (sysinfo(&info) != 0) {
        *used = 0;
        *total = 0;
        return;
    }
    unsigned long long unit = info.mem_unit ? info.mem_unit : 1;
    *total = (unsigned long long)info.totalram * unit;
    *used = *total - (unsigned long long)info.freeram * unit;
#endif
}

void nk_disk_info(unsigned long long *used, unsigned long long *total) {
#if defined(__APPLE__)
    struct statfs fs;
    if (statfs("/", &fs) != 0) {
        *used = 0;
        *total = 0;
        return;
    }
    unsigned long long block = fs.f_bsize;
    *total = (unsigned long long)fs.f_blocks * block;
    *used = (unsigned long long)(fs.f_blocks - fs.f_bfree) * block;
#else
    struct statvfs fs;
    if (statvfs("/", &fs) != 0) {
        *used = 0;
        *total = 0;
        return;
    }
    unsigned long long block = fs.f_frsize ? fs.f_frsize : fs.f_bsize;
    *total = (unsigned long long)fs.f_blocks * block;
    *used = (unsigned long long)(fs.f_blocks - fs.f_bfree) * block;
#endif
}
