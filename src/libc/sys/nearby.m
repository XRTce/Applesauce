/*
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0.
 * If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */
// Local game discovery only. No game data is passed through Bonjour.
#import <Foundation/Foundation.h>
#include <netinet/in.h>

static NSString *const serviceType = @"_applesauce-mc2._udp.";

@interface MCNearby : NSObject <NSNetServiceDelegate, NSNetServiceBrowserDelegate>
@property(atomic) BOOL stopped;
@property(nonatomic, strong) NSNetService *publication;
@property(nonatomic, strong) NSNetServiceBrowser *browser;
@property(nonatomic, strong) NSMutableDictionary<NSString *, NSNetService *> *services;
@property(nonatomic, strong) NSMutableDictionary<NSString *, NSArray<NSNumber *> *> *addresses;
@end

@implementation MCNearby
- (void)start:(uint16_t)port {
    self.services = [NSMutableDictionary dictionary];
    self.addresses = [NSMutableDictionary dictionary];
    if (port) {
        self.publication = [[NSNetService alloc] initWithDomain:@"local." type:serviceType
            name:NSUUID.UUID.UUIDString port:port];
        self.publication.delegate = self;
        [self.publication publish];
        return;
    }
    self.browser = [NSNetServiceBrowser new];
    self.browser.delegate = self;
    [self.browser searchForServicesOfType:serviceType inDomain:@"local."];
}

- (void)netServiceBrowser:(NSNetServiceBrowser *)browser didFindService:(NSNetService *)service moreComing:(BOOL)more {
    if (self.services.count >= 32 || self.services[service.name]) return;
    self.services[service.name] = service;
    service.delegate = self;
    [service resolveWithTimeout:8];
}

- (void)netServiceBrowser:(NSNetServiceBrowser *)browser didRemoveService:(NSNetService *)service moreComing:(BOOL)more {
    [self.services[service.name] stop];
    [self.services removeObjectForKey:service.name];
    @synchronized(self) { [self.addresses removeObjectForKey:service.name]; }
}

- (void)netServiceDidResolveAddress:(NSNetService *)service {
    if (self.services[service.name] != service || service.port != 7891) return;
    NSMutableArray *ips = [NSMutableArray array];
    for (NSData *data in service.addresses) {
        if (data.length < sizeof(struct sockaddr_in)) continue;
        const struct sockaddr_in *address = data.bytes;
        if (address->sin_family == AF_INET) [ips addObject:@(ntohl(address->sin_addr.s_addr))];
    }
    @synchronized(self) { self.addresses[service.name] = ips; }
}

- (void)retryResolve:(NSNetService *)service {
    if (!self.stopped && self.services[service.name] == service) {
        [service resolveWithTimeout:8];
    }
}

- (void)netService:(NSNetService *)service didNotResolve:(NSDictionary *)error {
    if (self.services[service.name] == service) {
        [self performSelector:@selector(retryResolve:) withObject:service afterDelay:2];
    }
}

- (void)netService:(NSNetService *)service didNotPublish:(NSDictionary *)error {
    NSLog(@"LAN advertising failed %@", error);
}

- (void)netServiceBrowser:(NSNetServiceBrowser *)browser didNotSearch:(NSDictionary *)error {
    NSLog(@"LAN discovery failed %@", error);
}

- (void)stop {
    [NSObject cancelPreviousPerformRequestsWithTarget:self];
    [self.browser stop];
    [self.publication stop];
    for (NSNetService *service in self.services.allValues) [service stop];
    [self.services removeAllObjects];
}
@end

// SDL owns the main thread. Run Bonjour callbacks independently of guest frames.
void *mc_start(uint16_t port) {
    MCNearby *peer = [MCNearby new];
    [NSThread detachNewThreadWithBlock:^{
        @autoreleasepool {
            [peer start:port];
            while (!peer.stopped) {
                @autoreleasepool {
                    NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:0.2];
                    if (![NSRunLoop.currentRunLoop runMode:NSDefaultRunLoopMode beforeDate:deadline]) {
                        [NSThread sleepUntilDate:deadline];
                    }
                }
            }
            [peer stop];
        }
    }];
    return (__bridge_retained void *)peer;
}

void mc_stop(void *handle) {
    MCNearby *peer = (__bridge_transfer MCNearby *)handle;
    peer.stopped = YES;
}

size_t mc_peers(void *handle, uint32_t *ips, size_t capacity) {
    MCNearby *peer = (__bridge MCNearby *)handle;
    size_t count = 0;
    @synchronized(peer) {
        for (NSArray *addresses in peer.addresses.allValues) {
            for (NSNumber *ip in addresses) {
                if (count < capacity) ips[count++] = ip.unsignedIntValue;
            }
        }
    }
    return count;
}
