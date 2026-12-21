| session | candidate | n | median ms | min | max | sd/mean | load1 min-max |
|---|---|---:|---:|---:|---:|---:|---|
| home-cold | stock | 12 | 1358.9 | 1293.9 | 1435.3 | 3.2% | 5.19-9.48 |
| home-cold | adb2 | 12 | 1458.5 | 1422.2 | 1502.6 | 1.5% | 5.19-9.48 |
| home-cold | stock_again | 12 | 1349.2 | 1304.9 | 1386.9 | 2.0% | 5.19-9.48 |
| home-warm | stock | 12 | 1360.4 | 1298.2 | 1419.7 | 2.7% | 6.38-8.14 |
| home-warm | adb2 | 12 | 802.8 | 755.4 | 862.0 | 4.4% | 6.38-8.14 |
| home-warm | pipe | 12 | 782.4 | 702.7 | 796.0 | 3.4% | 6.38-8.14 |
| home-warm | stock_again | 12 | 1377.9 | 1328.2 | 1426.7 | 2.0% | 6.38-8.14 |
| settings-cold | stock | 12 | 866.2 | 813.8 | 927.1 | 3.0% | 6.31-8.93 |
| settings-cold | adb2 | 12 | 950.1 | 907.3 | 979.2 | 2.6% | 6.31-8.93 |
| settings-cold | stock_again | 12 | 872.3 | 832.1 | 914.2 | 2.5% | 6.31-8.93 |
| settings-warm | stock | 12 | 876.2 | 834.3 | 925.3 | 2.7% | 5.90-8.94 |
| settings-warm | adb2 | 12 | 724.2 | 659.4 | 780.4 | 4.6% | 5.90-8.94 |
| settings-warm | pipe | 12 | 693.9 | 623.4 | 927.7 | 10.4% | 5.90-8.94 |
| settings-warm | stock_again | 12 | 866.7 | 814.5 | 1171.9 | 10.1% | 5.90-8.94 |

- home-cold: cold excess over adjacent stock (adb2 - mean(stock, stock_again)) {'median': 113.28249999999991, 'min': 28.814999999999827, 'max': 165.12999999999988, 'all': [138.9, 87.9, 132.5, 154.2, 28.8, 61.6, 74.4, 123.2, 108.8, 165.1, 96.7, 117.8], 'over_200': 0}; outcome {'via': {'stock-adb': 12}, 'agent_installed_true': 12, 'agent_on_device_after': 12, 'abandoned': 0, 'install_failed': 0, 'rounds_with_part_after': [], 'parts_seen_before_rm': []}
- home-cold: stock/adb2 ratio of medians 0.93x (median of per-round ratios 0.93x); stock drift -0.7%; invalid rows 0; pixels {'rounds': 12, 'control_identical': 9, 'adb2_identical_to_adjacent_stock': 12, 'adb2_differs_with_valid_control': [], 'negative_control_diff_pixels': 1, 'pipe_identical': 0}
- home-warm: stock/adb2 ratio of medians 1.69x (median of per-round ratios 1.70x); stock drift +1.3%; adb2 - pipe 20.4 ms; pipe ratio 1.74x; invalid rows 0; pixels {'rounds': 12, 'control_identical': 10, 'adb2_identical_to_adjacent_stock': 12, 'adb2_differs_with_valid_control': [], 'negative_control_diff_pixels': 1, 'pipe_identical': 10}
- settings-cold: cold excess over adjacent stock (adb2 - mean(stock, stock_again)) {'median': 79.43500000000006, 'min': 36.25, 'max': 125.84499999999991, 'all': [96.9, 45.1, 105.8, 75.6, 54.2, 67.0, 125.8, 48.9, 100.7, 107.1, 36.2, 83.2], 'over_200': 0}; outcome {'via': {'stock-adb': 12}, 'agent_installed_true': 12, 'agent_on_device_after': 12, 'abandoned': 0, 'install_failed': 0, 'rounds_with_part_after': [], 'parts_seen_before_rm': []}
- settings-cold: stock/adb2 ratio of medians 0.91x (median of per-round ratios 0.92x); stock drift +0.7%; invalid rows 0; pixels {'rounds': 12, 'control_identical': 12, 'adb2_identical_to_adjacent_stock': 12, 'adb2_differs_with_valid_control': [], 'negative_control_diff_pixels': 1, 'pipe_identical': 0}
- settings-warm: stock/adb2 ratio of medians 1.21x (median of per-round ratios 1.20x); stock drift -1.1%; adb2 - pipe 30.3 ms; pipe ratio 1.26x; invalid rows 0; pixels {'rounds': 12, 'control_identical': 10, 'adb2_identical_to_adjacent_stock': 12, 'adb2_differs_with_valid_control': [], 'negative_control_diff_pixels': 1, 'pipe_identical': 10}
