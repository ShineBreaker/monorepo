cmake_minimum_required(VERSION 3.20)
project(nosd_core_bridge VERSION 0.1.0 LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)
set(CMAKE_AUTOMOC ON)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)
if(CMAKE_CXX_COMPILER_ID MATCHES "GNU|Clang")
    add_compile_options(-Wall -Wextra)
endif()

find_package(Qt6 6.5 REQUIRED COMPONENTS Core Network Qml)
set(NOSD_QML_INSTALL_DIR "lib/qt6/qml/Nosd/Core" CACHE STRING
    "Install destination for the Nosd.Core QML plugin (relative to prefix)")

add_library(nosd_core_lib STATIC
    src/cbor_codec.cpp src/cbor_codec.hpp
    src/transport.cpp src/transport.hpp
    src/list_model.cpp src/list_model.hpp
    src/ring_series.cpp src/ring_series.hpp
    src/domain_object.cpp src/domain_object.hpp
    src/nosd_core.cpp src/nosd_core.hpp
    src/subscription.cpp src/subscription.hpp
)
target_include_directories(nosd_core_lib PUBLIC ${CMAKE_CURRENT_SOURCE_DIR}/src)
target_link_libraries(nosd_core_lib PUBLIC Qt6::Core Qt6::Network Qt6::Qml)

add_library(nosd_core_plugin MODULE
    src/plugin.cpp src/plugin.hpp
)
target_link_libraries(nosd_core_plugin PRIVATE nosd_core_lib Qt6::Qml)
set_target_properties(nosd_core_plugin PROPERTIES
    LIBRARY_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}/qml/Nosd/Core"
    OUTPUT_NAME "nosd_core_plugin"
)
file(MAKE_DIRECTORY "${CMAKE_BINARY_DIR}/qml/Nosd/Core")
configure_file(${CMAKE_CURRENT_SOURCE_DIR}/qmldir "${CMAKE_BINARY_DIR}/qml/Nosd/Core/qmldir" COPYONLY)
configure_file(${CMAKE_CURRENT_SOURCE_DIR}/nosd_core.qmltypes "${CMAKE_BINARY_DIR}/qml/Nosd/Core/nosd_core.qmltypes" COPYONLY)

install(TARGETS nosd_core_plugin
    LIBRARY DESTINATION ${NOSD_QML_INSTALL_DIR}
)
install(FILES ${CMAKE_CURRENT_SOURCE_DIR}/qmldir
    ${CMAKE_CURRENT_SOURCE_DIR}/nosd_core.qmltypes
    DESTINATION ${NOSD_QML_INSTALL_DIR}
)

include(CTest)
if(BUILD_TESTING)
    find_package(Qt6 REQUIRED COMPONENTS Test)

    add_executable(test_cbor_codec tests/test_cbor_codec.cpp)
    target_link_libraries(test_cbor_codec PRIVATE nosd_core_lib Qt6::Test)
    add_test(NAME test_cbor_codec COMMAND test_cbor_codec)

    add_executable(test_list_model tests/test_list_model.cpp)
    target_link_libraries(test_list_model PRIVATE nosd_core_lib Qt6::Test)
    add_test(NAME test_list_model COMMAND test_list_model)

    add_executable(test_transport_and_core tests/test_transport_and_core.cpp)
    target_link_libraries(test_transport_and_core PRIVATE nosd_core_lib Qt6::Test)
    target_compile_definitions(test_transport_and_core PRIVATE
        NOSD_BRIDGE_QML_DIR="${CMAKE_BINARY_DIR}/qml"
    )
    add_dependencies(test_transport_and_core nosd_core_plugin)
    add_test(NAME test_transport_and_core COMMAND test_transport_and_core)

    add_executable(test_live_daemon tests/test_live_daemon.cpp)
    target_link_libraries(test_live_daemon PRIVATE nosd_core_lib Qt6::Test)
    target_compile_definitions(test_live_daemon PRIVATE
        NOSD_BRIDGE_SOURCE_DIR="${CMAKE_CURRENT_SOURCE_DIR}"
    )
    add_test(NAME test_live_daemon COMMAND test_live_daemon)
endif()
