// SPDX-License-Identifier: MIT
// Compatibility declarations when building NativeAdrenoMetalV2 against an iPhoneOS SDK older than iOS 17/18/26.
#ifndef NM_V2_METAL_SDK26_COMPAT_H
#define NM_V2_METAL_SDK26_COMPAT_H

#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include <TargetConditionals.h>

#if TARGET_OS_IPHONE && (!defined(__IPHONE_17_0) || __IPHONE_OS_VERSION_MAX_ALLOWED < 170000)

NS_ASSUME_NONNULL_BEGIN

typedef MTLArgumentAccess MTLBindingAccess;

static constexpr MTLDataType MTLDataTypeBFloat = static_cast<MTLDataType>(121);
static constexpr MTLDataType MTLDataTypeBFloat2 = static_cast<MTLDataType>(122);
static constexpr MTLDataType MTLDataTypeBFloat3 = static_cast<MTLDataType>(123);
static constexpr MTLDataType MTLDataTypeBFloat4 = static_cast<MTLDataType>(124);

static constexpr MTLLanguageVersion MTLLanguageVersion3_1 = static_cast<MTLLanguageVersion>((3u << 16) + 1u);
static constexpr MTLLanguageVersion MTLLanguageVersion3_2 = static_cast<MTLLanguageVersion>((3u << 16) + 2u);

typedef NS_ENUM(NSInteger, MTLShaderValidation) {
    MTLShaderValidationDefault = 0,
    MTLShaderValidationEnabled = 1,
    MTLShaderValidationDisabled = 2,
};

static constexpr NSUInteger MTLAttributeStrideStatic = NSUIntegerMax;

typedef NS_ENUM(NSInteger, MTLBufferSparseTier) {
    MTLBufferSparseTierNone = 0,
    MTLBufferSparseTier1 = 1,
};

typedef NS_ENUM(NSInteger, MTLTextureSparseTier) {
    MTLTextureSparseTierNone = 0,
    MTLTextureSparseTier1 = 1,
};

@protocol MTLAllocation <NSObject>
@property (readonly) NSUInteger allocatedSize;
@end

@interface MTLResidencySetDescriptor : NSObject <NSCopying>
@property (nullable, copy, nonatomic) NSString *label;
@property (nonatomic) NSUInteger initialCapacity;
@end

@protocol MTLResidencySet <NSObject>
@property (readonly) id<MTLDevice> device;
@property (readonly, nullable) NSString *label;
@property (readonly) uint64_t allocatedSize;
@property (readonly) NSUInteger allocationCount;
@property (readonly, copy) NSArray<id<MTLAllocation>> *allAllocations;
- (void)requestResidency;
- (void)endResidency;
- (void)addAllocation:(id<MTLAllocation>)allocation;
- (void)addAllocations:(const id<MTLAllocation> _Nonnull[_Nonnull])allocations count:(NSUInteger)count;
- (void)removeAllocation:(id<MTLAllocation>)allocation;
- (void)removeAllocations:(const id<MTLAllocation> _Nonnull[_Nonnull])allocations count:(NSUInteger)count;
- (void)removeAllAllocations;
- (BOOL)containsAllocation:(id<MTLAllocation>)allocation;
- (void)commit;
@end

@interface MTLFunctionReflection : NSObject
@property (readonly) NSArray<id<MTLBinding>> *bindings;
@end

NS_ASSUME_NONNULL_END

#endif
#endif
